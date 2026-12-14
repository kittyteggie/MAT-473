//! uwu.py: pruebas de texto de test_uwulock.py y test_points.py.
use std::collections::HashSet;
use tagbot_py::Random;
use tagbot_uwu::{_escape, FACES, LOUD_FACES, mock, seal, seal_short, speak, unmask, uwuify};

macro_rules! cases {
    ($name:ident,$ty:ty) => {
        serde_json::from_str::<Vec<$ty>>(include_str!(concat!(
            "golden/",
            stringify!($name),
            ".json"
        )))
        .unwrap()
    };
}

#[test]
fn test_spanish_sounds() {
    for [text, expected] in cases!(test_spanish_sounds, [String; 2]) {
        assert_eq!(speak(&text, false, None), expected)
    }
}

#[test]
fn test_every_message_changes_and_ends_in_a_face() {
    for text in cases!(test_every_message_changes_and_ends_in_a_face, String) {
        let result = uwuify(&text, None, false, &[]);
        assert_ne!(result, text);
        assert!(
            FACES
                .iter()
                .chain(LOUD_FACES)
                .any(|face| result.ends_with(&format!(" {}", _escape(face))))
        );
        assert_eq!(result, uwuify(&text, None, false, &[]));
    }
}

fn seeded(text: &str, seed: u64) -> String {
    uwuify(text, Some(&mut Random::from_u64(seed)), false, &[])
}

#[test]
fn test_shouting_gets_loud_faces_and_decorations_vary() {
    let shout = uwuify("QUE ES ESO", None, false, &[]);
    assert!(
        LOUD_FACES
            .iter()
            .any(|face| shout.ends_with(&format!(" {}", _escape(face))))
    );
    let long =
        "hola amigo, ¿cómo estás? yo bien. la verdad es que mañana vamos a la playa. ".repeat(4);
    let results: HashSet<_> = (0..30).map(|seed| seeded(&long, seed)).collect();
    assert!(results.len() > 20);
    let mut any = false;
    for result in &results {
        let chars: Vec<_> = result.chars().collect();
        let count = chars
            .windows(3)
            .enumerate()
            .filter(|&(i, w)| {
                w[0].is_alphabetic()
                    && w[1] == '-'
                    && w[0].eq_ignore_ascii_case(&w[2])
                    && (i == 0
                        || !chars[i - 1].is_alphanumeric() && !matches!(chars[i - 1], '-' | '_'))
            })
            .count();
        any |= count > 0;
        assert!(count <= 2);
    }
    assert!(any && results.iter().any(|s| s.contains('*')));
}

#[test]
fn test_japanese_words_interjections_and_honorifics() {
    let text = "hola amigo, gracias. eres muy tonto. te quiero <@123>. nos vemos";
    let joined = (0..40)
        .map(|seed| seeded(text, seed))
        .collect::<Vec<_>>()
        .join(" ");
    for word in ["tomodachi", "baka", "<@123>-", "howa", "gwacias"] {
        assert!(joined.contains(word))
    }
    for choices in [
        &["arigat", "domo"][..],
        &["konnichiwa", "moshi", "yahallo"],
        &["daisuki", "aishiteru"],
        &["sayonara", "mata ne", "bai", "ja ne"],
        &["desu", "ne\\~", "nya", "ara ara", "にゃん", "kyaa"],
    ] {
        assert!(choices.iter().any(|w| joined.contains(w)));
    }
    assert!(!joined.contains("awigat"));
    assert!(
        seeded("QUE ES ESO HERMANO", 3)
            .replace("E-E", "E")
            .replace("Q-Q", "Q")
            .replace("O-O", "O")
            .contains("QWE ES ESO ONII-CHAN")
    );
}

#[test]
fn test_discord_syntax_is_left_alone() {
    let keep = [
        "<@123>",
        "<@&4>",
        "<#45>",
        "<a:baila:999>",
        "<:sol:1>",
        "<t:1700000000:R>",
        ":fire:",
        "@everyone",
        "https://ex.com/rr?l=1",
        "<https://lol.com>",
        "`rl`",
        "```\nperro\n```",
        "(https://x.com/lol)",
    ];
    let result = seeded(
        &format!("mira {} [link largo](https://x.com/lol)", keep.join(" ")),
        1,
    );
    for item in keep {
        assert!(result.contains(item))
    }
    assert!(result.contains("wawgo](https://x.com/lol)"));
}

#[test]
fn test_faces_never_turn_into_formatting() {
    assert_eq!(_escape("nya~"), "nya\\~");
    assert_eq!(_escape("(ﾉ´ヮ`)ﾉ*: ･ﾟ"), "(ﾉ´ヮ\\`)ﾉ\\*: ･ﾟ");
}

#[test]
fn test_disguised_text_does_not_pass() {
    for text in cases!(test_disguised_text_does_not_pass, String) {
        assert!(!seal(&text, "uwu", &[]).to_lowercase().contains("hola"));
        let result = seal(&text, "mock", &[]);
        assert!(result.contains("hOlA") || result.contains("HoLa"));
    }
}

#[test]
fn test_sealing_keeps_what_discord_needs() {
    for keep in [
        "🇵🇪",
        "👨‍👩‍👧",
        "año 1 2 3",
        "안녕",
        "❤️ 100% ¿qué? ¡sí!",
        "こんにちは",
    ] {
        assert_eq!(unmask(keep), keep)
    }
    let text = "<@12> <#3> <t:1700000000:R> <id:guide> <id:linked-roles> <:hola_libre:99>";
    let link = "https://discord.com/channels/1/2/3";
    for mode in ["uwu", "mock"] {
        let result = seal(&format!("{text} {link}"), mode, &[]);
        for keep in text.split_whitespace().take(5).chain([link]) {
            assert!(result.contains(keep))
        }
        assert!(result.contains("<:uwu:99>"));
    }
    assert_eq!(mock("`hola`", false, &[]), "`hola`");
}

#[test]
fn test_no_word_gets_through() {
    let word = regex::Regex::new(r"[\pL\p{Nl}\p{No}]{2,}").unwrap();
    for text in cases!(test_no_word_gets_through, String) {
        let written: HashSet<_> = word.find_iter(&text).map(|m| m.as_str()).collect();
        for result in [seal(&text, "uwu", &[]), seal_short(&text, "uwu")] {
            assert!(
                !word
                    .find_iter(&result)
                    .any(|m| written.contains(m.as_str())),
                "{result}"
            );
            assert!(
                !word.find_iter(&result.to_lowercase()).any(|m| matches!(
                    m.as_str(),
                    "hola" | "soy" | "kers" | "todo" | "esto" | "nota"
                )),
                "{result}"
            );
        }
        assert_ne!(seal(&text, "mock", &[]), text);
        assert_ne!(seal_short(&text, "mock"), text);
    }
}

#[test]
fn test_what_a_single_letter_or_a_link_shows() {
    let k = seal("k", "uwu", &[]);
    assert!(FACES.iter().any(|face| _escape(face) == k));
    for link in [
        "https://tenor.com/view/hola-soy-libre-gif-1",
        "HTTPS://hola.soy/libre?no=si",
    ] {
        for mode in ["uwu", "mock"] {
            let result = seal(&format!("mira {link}, jaja"), mode, &[]);
            assert!(!result.contains("://") && !result.to_lowercase().contains("libre"));
        }
    }
    assert_eq!(seal("[mira](https://a.com/b)", "mock", &[]), "[mIrA]");
    let many = (0..8)
        .map(|n| format!("<:e{n}x:{n}>"))
        .collect::<Vec<_>>()
        .join(" ");
    assert_eq!(seal(&many, "mock", &[]).matches("<:uwu:").count(), 3);
    assert_ne!(seal("きょうは", "mock", &[]), "きょうは");
    assert_eq!(seal("hOlA", "mock", &[]), "HoLa");
}

#[test]
fn test_letters_made_of_signs_and_drawings() {
    for [text, plain] in cases!(test_letters_made_of_signs_and_drawings, [String; 2]) {
        assert_eq!(unmask(&text), plain);
    }
    let drawn = seal("```\n.#.  # #\n# #  # #\n'#\\  ###\n```", "uwu", &[]);
    assert!(!drawn.contains('#') && drawn.contains("qwitado"));
}

#[test]
fn test_mock_text() {
    assert_eq!(
        mock("hola qué tal <@123> https://x.com/AbC", false, &[]),
        "hOlA qUé TaL <@123> https://x.com/AbC"
    );
}

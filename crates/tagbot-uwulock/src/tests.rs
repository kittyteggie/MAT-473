//! test_uwulock.py: funciones puras y casos generados por la referencia.
use super::*;
use tagbot_discord::messages;
use text::*;
#[test]
fn reference() {
    let cases: Vec<Vec<Value>> =
        serde_json::from_str(include_str!("../tests/golden/reference.json")).unwrap();
    assert_eq!(cases.len(), 1396);
    for case in cases {
        let input = s(&case[1]);
        let actual = match s(&case[0]) {
            "duration" => json!(admin::parse_duration(input)),
            "key" => json!(audit::plain_key(input)),
            "username" => json!(webhook_username(input)),
            "repeat" => json!(audit::repeats(input, s(&case[2]))),
            "split" => json!(split_message(input, case[2].as_u64().unwrap() as usize)),
            "transform" => json!(transform(input, ",ask", s(&case[2]))),
            "links" => json!(
                links::image_links(input)
                    .into_iter()
                    .map(|l| (l.url, l.label, &input[l.start..l.end]))
                    .collect::<Vec<_>>()
            ),
            _ => unreachable!(),
        };
        assert_eq!(&actual, case.last().unwrap(), "{case:?}");
    }
}
#[test]
fn test_durations() {
    for (s, n) in [
        ("10m", 600),
        ("10 min", 600),
        ("2h", 7200),
        ("1h30m", 5400),
        ("1h 30m", 5400),
        ("1 hora y 30 minutos", 5400),
        ("3 días", 259200),
        ("1 semana", 604800),
        ("45s", 45),
        ("1,5h", 5400),
        ("9999d", 31536000),
    ] {
        assert_eq!(admin::parse_duration(s), Some(n))
    }
}
#[test]
fn test_bad_durations() {
    for s in ["", "mañana", "10", "10 años", "2h algo", "0m"] {
        assert_eq!(admin::parse_duration(s), None)
    }
}
#[test]
fn test_long_messages_are_split_and_names_are_accepted_by_discord() {
    let parts = split_message(&"palabra ".repeat(600), 2000);
    assert_eq!(parts.len(), 3);
    assert_eq!(parts.join(" ").split_whitespace().count(), 600);
    assert_eq!(
        split_message(&"x".repeat(4500), 2000),
        ["x".repeat(2000), "x".repeat(2000), "x".repeat(500)]
    );
    assert_eq!(
        webhook_username("Discord Clyde fan"),
        "Dis\u{200b}cord Cly\u{200b}de fan"
    );
}
#[test]
fn test_long_messages_and_embeds_fit() {
    assert_eq!(
        split_message(&"🙂".repeat(1500), 2000),
        ["🙂".repeat(1000), "🙂".repeat(500)]
    );
    let start = "no".repeat(995);
    assert_eq!(
        split_message(&format!("{start}<@123456789012345678> aaaaaaaaaa"), 2000)[0],
        start
    );
    let mut e = vec![
        json!({"description":"no".repeat(1100),"title":"hola","author":{"name":"hola perro"},"fields":[{"name":"hola","value":"perro"}]});
        2
    ];
    for embed in &mut e {
        sealed_embed(embed, "uwu", true)
    }
    fit_embeds(&mut e);
    assert!(e.iter().map(messages::embed_len).sum::<usize>() <= 6000);
    assert_eq!(e[0]["author"]["name"], "howa pewo");
}
#[test]
fn test_links_that_may_show_a_picture() {
    let url = "https://cdn.discordapp.com/attachments/1/2/logo_55.png";
    let text = format!("a ||{url}?ex=1&|| [mira]({url}) <{url}> `{url}` https://x.com/a");
    let l = links::image_links(&text);
    assert_eq!(l.len(), 2);
    assert_eq!(l[0].url, format!("{url}?ex=1&"));
    assert!(l[0].hidden);
    assert_eq!(l[1].label, "mira");
    assert_eq!(&text[l[1].start..l[1].end], format!("[mira]({url})"));
}
#[test]
fn test_readings_and_transparent_pictures() {
    use image::{Rgba, RgbaImage};
    let reading=ocr::parse_reading(r#"{"mensaje":false,"lineas":[{"t":"hola","c":[0,10,500,90]},{"t":"adiós","c":[0,600,500,700]}]}"#,2).unwrap();
    assert_eq!(reading.text(), "hola\nadiós");
    assert!((reading.frames[1][0].area[1] - 0.2).abs() < 1e-6);
    assert!(ocr::parse_reading("no", 1).is_none());
    assert!(ocr::frames_of(b"no es una imagen").is_none());
    for (color, bg) in [(255u8, 25), (0, 255)] {
        let img = RgbaImage::from_fn(100, 50, |x, y| {
            Rgba([
                color,
                color,
                color,
                if (40..60).contains(&x) && (20..30).contains(&y) {
                    255
                } else {
                    0
                },
            ])
        });
        let source = ocr::column(&[Arc::new(img)]).unwrap();
        let rgb = image::load_from_memory(&source.data).unwrap().into_rgb8();
        assert!(
            rgb.get_pixel(5, 5)[0].abs_diff(bg) < 8 && rgb.get_pixel(50, 25)[0].abs_diff(color) < 8
        );
    }
}
#[test]
fn repeated_lines_only_across_adjacent_frames() {
    let r=ocr::parse_reading(r#"{"mensaje":true,"lineas":[{"t":"a","c":[0,0,50,50]},{"t":"a","c":[0,10,50,60]},{"t":"a","c":[0,300,50,400]},{"t":"a","c":[0,900,50,910]}]}"#,4).unwrap();
    assert_eq!(r.text(), "a\na\na");
    assert!(audit::repeats(
        "neko say y si hago esto?",
        "y si hago esto?\nEnviado por Sami"
    ));
    assert!(audit::repeats("nekosay hola", "hola"));
    assert!(!audit::repeats("hola", "Horario de la semana") && !audit::repeats("si", "así"));
}

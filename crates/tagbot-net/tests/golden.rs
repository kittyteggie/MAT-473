//! services.py — casos generados con la implementación de referencia.
use tagbot_net::{HTMLText, discord_media_key, is_public_address, signature_expiry};

#[test]
fn addresses() {
    let rows: Vec<(String, bool)> =
        serde_json::from_str(include_str!("golden/addresses.json")).unwrap();
    for (input, expected) in rows {
        assert_eq!(is_public_address(&input), expected, "{input:?}");
    }
}
#[test]
fn urls() {
    let rows: Vec<(String, Option<String>, f64)> =
        serde_json::from_str(include_str!("golden/urls.json")).unwrap();
    for (input, key, expiry) in rows {
        assert_eq!(
            discord_media_key(&input).as_deref(),
            key.as_deref(),
            "{input:?}"
        );
        assert_eq!(signature_expiry(&input), expiry, "{input:?}");
    }
}
#[test]
fn html() {
    let rows: Vec<(String, String)> =
        serde_json::from_str(include_str!("golden/html.json")).unwrap();
    for (input, expected) in rows {
        assert_eq!(HTMLText::parse(&input), expected, "{input:?}");
    }
}

#[test]
fn downloads() {
    let rows: Vec<(String, Vec<u8>, String)> =
        serde_json::from_str(include_str!("golden/downloads.json")).unwrap();
    for (label, bytes, expected) in rows {
        let mut download = tagbot_net::Download::new(bytes, "", 200, "text/plain");
        download.charset = label;
        assert_eq!(
            download.text(),
            expected,
            "{} {:?}",
            download.charset,
            download.data
        );
    }
}

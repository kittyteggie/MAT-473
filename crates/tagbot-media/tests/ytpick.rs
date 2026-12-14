//! Pruebas de tests/test_ytpick.py.
use serde_json::{Value, json};
use tagbot_media::ytpick::{choose, clean_pixels};
const MB: u64 = 1024 * 1024;
fn sound(id: &str, kbps: u64, seconds: u64, codec: &str) -> Value {
    json!({"format_id":id,"vcodec":"none","acodec":codec,"abr":kbps,"filesize":kbps*125*seconds,"protocol":"https"})
}
fn video(id: &str, w: u64, h: u64, kbps: u64, seconds: u64, codec: &str) -> Value {
    json!({"format_id":id,"width":w,"height":h,"vcodec":codec,"fps":30,"acodec":"none","protocol":"https","filesize":kbps*125*seconds,"ext":"mp4"})
}
fn tiktok(side: u64, kbps: u64, codec: &str) -> Value {
    let mut f = video(&side.to_string(), side, side * 16 / 9, kbps, 10, codec);
    f["acodec"] = json!("aac");
    f
}
fn ids(formats: &[Value], seconds: u64, limit: u64) -> Vec<&str> {
    choose(formats, seconds as f64, limit)
        .into_iter()
        .map(|f| f["format_id"].as_str().unwrap())
        .collect()
}
fn youtube(s: u64) -> Vec<Value> {
    let a = |id, k| sound(id, k, s, "mp4a.40.2");
    let v = |id, w, h, k| video(id, w, h, k, s, "avc1.64001F");
    let mut surround = a("258", 388);
    surround["audio_channels"] = json!(6);
    let mut dub = a("dub", 128);
    dub["language_preference"] = json!(-5);
    let mut hls = v("270", 1920, 1080, 4700);
    hls["protocol"] = json!("m3u8_native");
    vec![
        a("139", 48),
        sound("251", 160, s, "opus"),
        a("140", 128),
        surround,
        dub,
        v("135", 854, 480, 530),
        v("136", 1280, 720, 1000),
        v("137", 1920, 1080, 3000),
        hls,
        video("248", 1920, 1080, 1150, s, "vp9"),
        video("401", 3840, 2160, 9000, s, "av01.0.12M.08"),
    ]
}
#[test]
fn test_tiktok_takes_the_higher_resolution_even_if_it_is_hevc() {
    let mut mark = tiktok(1080, 5000, "h264");
    mark["format_note"] = json!("watermarked");
    let formats = [mark, tiktok(576, 1200, "h264"), tiktok(1080, 1900, "h265")];
    assert_eq!(ids(&formats, 10, 50 * MB), ["1080"]);
    assert_eq!(choose(&formats, 10., 50 * MB)[0], &formats[2]);
    assert_eq!(
        ids(
            &[tiktok(576, 2240, "h264"), tiktok(720, 1175, "h265")],
            10,
            50 * MB
        ),
        ["576"]
    );
}
#[test]
fn test_youtube_depends_on_the_limit() {
    for (s, limit, wanted) in [
        (30, 50, "401"),
        (150, 60, "137"),
        (60, 10, "136"),
        (600, 50, "135"),
    ] {
        assert_eq!(ids(&youtube(s), s, limit * MB), [wanted, "140"]);
    }
}
#[test]
fn test_recoding_does_not_download_far_more_than_it_needs() {
    assert!(
        choose(&youtube(213), 213., 10 * MB)
            .iter()
            .map(|p| p["filesize"].as_u64().unwrap())
            .sum::<u64>()
            <= 40 * MB
    );
}
#[test]
fn test_sound_only_posts_and_unknown_sizes() {
    assert_eq!(
        ids(&[sound("140", 128, 60, "mp4a.40.2")], 60, 10 * MB),
        ["140"]
    );
    assert!(ids(&[], 0, 10 * MB).is_empty());
    assert_eq!(
        ids(
            &[json!({"format_id":"0","url":"https://x/v.mp4","ext":"mp4"})],
            0,
            10 * MB
        ),
        ["0"]
    );
}
#[test]
fn test_more_bits_or_fewer_frames_allow_more_pixels() {
    assert_eq!(clean_pixels(2000., 30.), 2. * clean_pixels(1000., 30.));
    assert!(clean_pixels(1000., 30.) > clean_pixels(1000., 60.));
    assert!(clean_pixels(1000., 60.) > clean_pixels(1000., 30.) / 2.);
}

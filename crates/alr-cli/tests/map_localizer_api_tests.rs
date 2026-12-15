use alr_cli::real_engines::{decode_base64, encode_base64, PlaygroundRealEngines};

#[test]
fn playground_map_localizer_demo_returns_the_expected_position() {
    let engines = PlaygroundRealEngines::new();
    let result = engines
        .localize_map(None, None, &[], &[], &[])
        .expect("demo call must succeed");
    assert_eq!(result["success"], true);
    assert_eq!(result["demo"], true);
    assert_eq!(result["found"], true);
    assert_eq!(result["correct"], true);
    assert_eq!(result["expected"]["x"], 168);
    assert_eq!(result["expected"]["y"], 96);
    assert_eq!(result["match"]["x"], 168);
    assert_eq!(result["match"]["y"], 96);
    assert!(result["match"]["score"].as_f64().unwrap() > 0.9);
    let map_image = result["map"]["image_base64"].as_str().unwrap();
    let crop_image = result["crop"]["image_base64"].as_str().unwrap();
    assert!(map_image.starts_with("data:image/png;base64,"));
    assert!(crop_image.starts_with("data:image/png;base64,"));
}

#[test]
fn playground_map_localizer_accepts_ignore_box_for_the_marker() {
    let engines = PlaygroundRealEngines::new();
    let result = engines
        .localize_map(None, None, &[(40, 28, 16, 16)], &[1.0], &[0.0])
        .expect("demo call with ignore box must succeed");
    assert_eq!(result["correct"], true);
    assert_eq!(result["match"]["x"], 168);
    assert_eq!(result["match"]["y"], 96);
    assert!(result["match"]["score"].as_f64().unwrap() > 0.95);
    assert_eq!(
        result["ignore_boxes"][0],
        serde_json::json!([40, 28, 16, 16])
    );
}
fn to_jpeg_data_url(data_url: &str, quality: u8) -> String {
    let payload = data_url
        .split_once(',')
        .map(|(_, rest)| rest)
        .unwrap_or(data_url);
    let bytes = decode_base64(payload).expect("base64 payload");
    let image = image::load_from_memory(&bytes)
        .expect("png decode")
        .to_rgb8();
    let mut out = Vec::new();
    let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality);
    encoder.encode_image(&image).expect("jpeg encode");
    format!("data:image/jpeg;base64,{}", encode_base64(&out))
}

#[test]
fn playground_map_localizer_matches_a_jpeg_photo_crop() {
    let engines = PlaygroundRealEngines::new();
    let demo = engines
        .localize_map(None, None, &[], &[], &[])
        .expect("demo call must succeed");
    let map_png = demo["map"]["image_base64"].as_str().unwrap();
    let crop_png = demo["crop"]["image_base64"].as_str().unwrap();
    let map_jpeg = to_jpeg_data_url(map_png, 70);
    let crop_jpeg = to_jpeg_data_url(crop_png, 55);
    let result = engines
        .localize_map(
            Some(&map_jpeg),
            Some(&crop_jpeg),
            &[(40, 28, 16, 16)],
            &[1.0],
            &[0.0],
        )
        .expect("jpeg call must succeed");
    assert_eq!(result["success"], true);
    assert_eq!(result["demo"], false);
    assert_eq!(result["found"], true);
    assert_eq!(result["match"]["x"], 168);
    assert_eq!(result["match"]["y"], 96);
    assert!(result["match"]["score"].as_f64().unwrap() > 0.9);
}

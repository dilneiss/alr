use alr_cli::real_engines::PlaygroundRealEngines;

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

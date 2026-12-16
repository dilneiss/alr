use alr_execution::{DesktopNotificationService, ThreatLevel, WindowsToastNotifier};
use alr_perception::{
    CctvSurveillanceEngine, DetectedEntityKind, PerimeterZone, RawImage, RgbaColor,
};
use std::time::Instant;

// i18n-exempt:start: Portuguese zone labels and notification payloads are test fixtures.

fn create_background(width: u32, height: u32, bg_color: RgbaColor) -> RawImage {
    let mut img = RawImage::new(width, height, vec![0; (width * height * 4) as usize]);
    img.fill(bg_color);
    img
}

#[test]
fn test_cctv_static_frame_no_motion() {
    let mut engine = CctvSurveillanceEngine::new();
    let bg_color = RgbaColor::new(30, 30, 30, 255);

    let frame1 = create_background(320, 240, bg_color);
    let frame2 = create_background(320, 240, bg_color);

    // The first frame establishes the reference background
    let events1 = engine.process_frame(&frame1);
    assert!(
        events1.is_empty(),
        "First calibration frame must not generate events"
    );

    // A second identical static frame must contain no motion
    let events2 = engine.process_frame(&frame2);
    assert!(
        events2.is_empty(),
        "A static frame with no motion must produce 0 events"
    );
}

#[test]
fn test_cctv_motion_detection_walking_person() {
    let mut engine = CctvSurveillanceEngine::new();
    let bg_color = RgbaColor::new(20, 20, 20, 255);
    let person_color = RgbaColor::new(220, 220, 220, 255);

    let frame1 = create_background(320, 240, bg_color);
    let mut frame2 = create_background(320, 240, bg_color);

    // Draws a silhouette with a typical vertical person morphology (20px wide x 50px tall => aspect ratio 2.5)
    let px = 100;
    let py = 80;
    let pw = 20;
    let ph = 50;
    frame2.draw_rect(px, py, pw, ph, person_color);

    engine.process_frame(&frame1);
    let events = engine.process_frame(&frame2);

    assert_eq!(events.len(), 1, "Must detect exactly one moving entity");
    let event = &events[0];
    assert_eq!(
        event.entity_kind,
        DetectedEntityKind::Pessoa,
        "An entity with a vertical aspect ratio of 2.5 must be classified as Person"
    );
    assert!(
        event.confidence >= 0.80,
        "Confidence must be high for a typical morphology"
    );
    assert_eq!(event.bbox.x, px);
    assert_eq!(event.bbox.y, py);
    assert_eq!(event.bbox.width, pw);
    assert_eq!(event.bbox.height, ph);
    assert_eq!(
        event.threat_level,
        ThreatLevel::Medio,
        "A person outside a restricted area must have a Medium threat level"
    );
    assert!(!event.tripwire_breached);
}

#[test]
fn test_cctv_restricted_perimeter_breach_critical_threat() {
    let mut engine = CctvSurveillanceEngine::new();
    // i18n-exempt: preserve a Portuguese zone label as localized input data.
    let zone = PerimeterZone::new("Servidores - Acesso Restrito", 140, 40, 100, 100, true);
    engine.add_zone(zone);

    let bg_color = RgbaColor::new(15, 15, 15, 255);
    let intruder_color = RgbaColor::new(255, 50, 50, 255);

    let frame1 = create_background(320, 240, bg_color);
    let mut frame2 = create_background(320, 240, bg_color);

    // Draw a person inside the restricted zone (x=160, y=60, w=20, h=52).
    frame2.draw_rect(160, 60, 20, 52, intruder_color);

    engine.process_frame(&frame1);
    let events = engine.process_frame(&frame2);

    assert_eq!(events.len(), 1);
    let ev = &events[0];
    assert_eq!(ev.entity_kind, DetectedEntityKind::Pessoa);
    assert!(
        ev.tripwire_breached,
        "It must record a restricted perimeter violation (tripwire breached)"
    );
    assert_eq!(
        ev.threat_level,
        ThreatLevel::InvasaoCritica,
        "A person intruding into a restricted perimeter MUST trigger ThreatLevel::InvasaoCritica"
    );
    assert!(
        ev.summary
            .contains("CRITICAL ALERT: Intrusion into restricted zone 'Servidores - Acesso Restrito' detected!"),
        "The summary must contain the exact name of the violated zone"
    );
}

#[test]
fn test_cctv_vehicle_parking_detection() {
    let mut engine = CctvSurveillanceEngine::new();
    let bg_color = RgbaColor::new(30, 30, 30, 255);
    let car_color = RgbaColor::new(50, 120, 200, 255);

    let frame1 = create_background(320, 240, bg_color);
    let mut frame2 = create_background(320, 240, bg_color);

    // Vehicle with a wide horizontal morphology (80px wide x 35px tall => aspect ratio ~0.44, inv ~2.28)
    frame2.draw_rect(50, 130, 80, 35, car_color);

    engine.process_frame(&frame1);
    let events = engine.process_frame(&frame2);

    assert_eq!(events.len(), 1);
    let ev = &events[0];
    assert_eq!(
        ev.entity_kind,
        DetectedEntityKind::Veiculo,
        "A wide horizontal object must be classified as Vehicle"
    );
    assert!(ev.confidence >= 0.85);
    assert_eq!(ev.threat_level, ThreatLevel::Baixo);
    assert!(!ev.tripwire_breached);
}

#[test]
fn test_cctv_windows_toast_notification_dispatch() {
    let notifier = WindowsToastNotifier::new(true); // deterministic dry-run for automated tests
    assert_eq!(notifier.notification_count(), 0);

    // Fires a critical intrusion notification
    let res = notifier.send_notification(
        "ALERTA DE SEGURANÇA ALR",
        "Intruso detectado no Perímetro Restrito dos Servidores!",
        ThreatLevel::InvasaoCritica,
    );
    assert!(res.is_ok());
    assert_eq!(notifier.notification_count(), 1);

    let last = notifier
        .last_notification()
        .expect("A notification must be recorded");
    assert_eq!(last.threat, ThreatLevel::InvasaoCritica);
    assert!(
        last.audible_alert,
        "A critical threat must trigger an audible alarm"
    );
    assert!(last.delivered);
    assert_eq!(last.title, "ALERTA DE SEGURANÇA ALR");

    // Fires a low-level notification (no audible alarm)
    let res2 = notifier.send_notification(
        "Movimento Detectado",
        "Veículo estacionado na doca externa",
        ThreatLevel::Baixo,
    );
    assert!(res2.is_ok());
    assert_eq!(notifier.notification_count(), 2);

    let last2 = notifier.last_notification().expect("Deve haver registro");
    assert_eq!(last2.threat, ThreatLevel::Baixo);
    assert!(
        !last2.audible_alert,
        "A low-level threat must not trigger an audible alarm"
    );

    // History cleanup
    notifier.clear_history();
    assert_eq!(notifier.notification_count(), 0);
}

#[test]
fn c128_invalid_buffers_preserve_background_and_valid_motion() {
    let mut engine = CctvSurveillanceEngine::new();
    let initial = create_background(31, 29, RgbaColor::new(20, 20, 20, 255));
    assert!(engine.process_frame(&initial).is_empty());
    for len in [0, 1, 31 * 29 * 4 - 1, 31 * 29 * 4 + 1, 31 * 29 * 4 + 4] {
        assert!(engine
            .process_frame(&RawImage::new(31, 29, vec![255; len]))
            .is_empty());
    }
    let mut moved = initial.clone();
    moved.draw_rect(3, 5, 7, 9, RgbaColor::new(200, 200, 200, 255));
    let events = engine.process_frame(&moved);
    assert_eq!(events.len(), 1);
    assert_eq!(
        (
            events[0].bbox.x,
            events[0].bbox.y,
            events[0].bbox.width,
            events[0].bbox.height
        ),
        (3, 5, 7, 9)
    );
    assert!(engine.process_frame(&moved).is_empty());
}

#[test]
fn c128_row_skip_preserves_alpha_and_zero_threshold_semantics() {
    let mut engine = CctvSurveillanceEngine::new();
    let initial = create_background(17, 19, RgbaColor::new(20, 20, 20, 255));
    assert!(engine.process_frame(&initial).is_empty());
    let mut alpha = initial.clone();
    for pixel in alpha.data.as_chunks_mut::<4>().0 {
        pixel[3] = 0;
    }
    assert!(engine.process_frame(&alpha).is_empty());
    engine.set_motion_threshold(0);
    let events = engine.process_frame(&alpha);
    assert_eq!(events.len(), 1);
    assert_eq!(
        (
            events[0].bbox.x,
            events[0].bbox.y,
            events[0].bbox.width,
            events[0].bbox.height
        ),
        (0, 0, 17, 19)
    );
    assert_eq!(events[0].motion_intensity, 1.0);
}

#[test]
fn test_cctv_submillisecond_cpu_latency() {
    let mut engine = CctvSurveillanceEngine::new();
    let bg_color = RgbaColor::new(20, 20, 20, 255);
    let obj_color = RgbaColor::new(200, 200, 200, 255);

    let frame1 = create_background(320, 240, bg_color);
    engine.process_frame(&frame1);

    // Runs 50 iterations with motion to measure stable latency
    let iterations = 50;
    let mut total_duration = std::time::Duration::ZERO;

    for i in 0..iterations {
        let mut frame = create_background(320, 240, bg_color);
        // Moves the object slightly on each iteration
        let x = 50 + (i % 80) as u32;
        let y = 60 + (i % 40) as u32;
        frame.draw_rect(x, y, 22, 50, obj_color);

        let start = Instant::now();
        let events = engine.process_frame(&frame);
        let elapsed = start.elapsed();

        total_duration += elapsed;
        assert_eq!(events.len(), 1);
    }
    let avg_duration = total_duration / iterations as u32;
    let avg_micros = avg_duration.as_micros();
    println!("Average processing time per frame: {} µs", avg_micros);

    let max_allowed = if cfg!(debug_assertions) {
        std::time::Duration::from_millis(5)
    } else {
        std::time::Duration::from_millis(1)
    };

    assert!(
        avg_duration < max_allowed,
        "Average CCTV engine latency ({:?}) must be strictly less than {:?}",
        avg_duration,
        max_allowed
    );
}

#[test]
fn test_cctv_ascii_feed_rendering() {
    let mut engine = CctvSurveillanceEngine::new();
    engine.add_zone(PerimeterZone::new("Zona Restrita", 100, 50, 100, 100, true));

    let bg_color = RgbaColor::new(10, 10, 10, 255);
    let obj_color = RgbaColor::new(230, 230, 230, 255);

    let frame1 = create_background(320, 240, bg_color);
    let mut frame2 = create_background(320, 240, bg_color);
    frame2.draw_rect(120, 70, 24, 52, obj_color);

    engine.process_frame(&frame1);
    let events = engine.process_frame(&frame2);

    let ascii = engine.render_ascii_feed(&frame2, &events, 40, 15);
    assert!(!ascii.is_empty());
    assert!(ascii.contains('+'));
    assert!(ascii.contains('|'));
    assert!(
        ascii.contains('P'),
        "Must contain the 'P' character representing a person in the ASCII grid"
    );
}
// i18n-exempt:end

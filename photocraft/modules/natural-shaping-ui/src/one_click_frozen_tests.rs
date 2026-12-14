use super::*;
use egui::{Context, Event, Pos2, RawInput, Rect};
use image::{GrayImage, Luma, Rgb, RgbImage};
use sha2::{Digest, Sha256};
use std::env;
use std::fs;

// Fresh synthetic inputs only. Never use an operator's project or generation backend.
fn seed(parent: &Path) {
    for (name, width, height, color) in [
        ("source.png", 160, 110, [20, 40, 60]),
        ("sketch.png", 80, 55, [255, 255, 255]),
        ("candidate.png", 240, 200, [70, 70, 80]),
    ] {
        RgbImage::from_pixel(width, height, Rgb(color))
            .save(parent.join(name))
            .unwrap();
    }
    GrayImage::from_fn(120, 100, |x, _| Luma([if x < 80 { 255 } else { 0 }]))
        .save(parent.join("mask.png"))
        .unwrap();
    let sha = |name: &str| format!("{:x}", Sha256::digest(fs::read(parent.join(name)).unwrap()));
    let plan = json!({
        "style":"highp", "choice":"B", "version":"V2", "confirmation":"fixture B",
        "design":"Keep the top left and the masked right side.",
        "source_sha256":sha("source.png"), "sketch_sha256":sha("sketch.png"),
        "crop_xyxy":[30,5,150,105], "review_xyxy":[45,25,120,93], "protect_xyxy":[[30,5,50,25]]
    });
    fs::write(parent.join("plan.json"), plan.to_string()).unwrap();
}

fn frame(ctx: &Context, panel: &mut OneClick, parent: &Path, events: Vec<Event>) {
    let raw = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(900., 1200.))),
        events,
        ..Default::default()
    };
    let mut out = ctx.run_ui(raw, |ui| {
        let _ = panel.ui(ui, parent);
    });
    out.textures_delta.clear();
}
fn click(ctx: &Context, panel: &mut OneClick, parent: &Path, name: &str) {
    let r = panel.controls[name]
        .as_array()
        .expect("missing highp review control");
    let pos = egui::pos2(
        ((r[0].as_f64().unwrap() + r[2].as_f64().unwrap()) / 2.) as f32,
        ((r[1].as_f64().unwrap() + r[3].as_f64().unwrap()) / 2.) as f32,
    );
    let mouse = |pressed| Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    frame(
        ctx,
        panel,
        parent,
        vec![Event::PointerMoved(pos), mouse(true)],
    );
    frame(ctx, panel, parent, vec![mouse(false)]);
    frame(ctx, panel, parent, vec![]);
}
#[test]
#[ignore = "requires NS_CHECK_CORE pointing to a freshly built standalone core"]
fn frozen_candidate_highp_switch_protection_and_export() {
    let ctx = Context::default();
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let parent = env::temp_dir().join(format!("自然美型-{}-{stamp}", std::process::id()));
    fs::create_dir(&parent).unwrap();
    seed(&parent);
    let cfg = Settings {
        core_executable: env::var("NS_CHECK_CORE").unwrap(),
        core_arguments: vec!["request".to_owned()],
        ..Settings::default()
    };
    let send = |q: &Value| run_core(&cfg, q, &Arc::new(AtomicBool::new(false))).unwrap();
    let input = parent.join("input");
    let job = parent.join("review");
    let mut panel = OneClick {
        highp: true,
        pending_plan: Some(input.clone()),
        ..Default::default()
    };
    let r = send(
        &json!({"op":HIGH_PREPARE,"job":input,"source":parent.join("source.png"),
            "sketch":parent.join("sketch.png"),"plan":parent.join("plan.json")}),
    );
    panel.update(&r, &ctx, &cfg);
    assert!(panel.prepared.is_some() && panel.result.is_none() && panel.background.is_none());
    let q = json!({"op":HIGH_PREVIEW,"prepared":input,"job":job,
            "plan_digest":panel.prepared.as_ref().unwrap()["plan_digest"],"candidate":parent.join("candidate.png"),
            "mask":parent.join("mask.png"),"feather":3});
    let r = send(&q);
    assert_eq!(r["result"]["final"]["outside"]["changed"], 0);
    panel.job = Some(parent.join("other"));
    panel.update(&r, &ctx, &cfg);
    assert!(!panel.ready());
    panel.job = Some(job.clone());
    panel.update(&r, &ctx, &cfg);
    assert!(panel.ready() && panel.background.is_none());
    for _ in 0..2 {
        frame(&ctx, &mut panel, &parent, vec![]);
    }
    assert_eq!(panel.review.inspect()["ready"], true);
    assert_eq!(panel.review.inspect()["scope"], "full");
    click(&ctx, &mut panel, &parent, "inline_toggle");
    assert_eq!(panel.review.inspect()["before"], true);
    click(&ctx, &mut panel, &parent, "inline_detail");
    assert_eq!(panel.review.inspect()["scope"], "detail");
    assert_eq!(panel.review.inspect()["before"], false);
    assert_eq!(panel.review.inspect()["ready"], true);
    click(&ctx, &mut panel, &parent, "inline_toggle");
    assert_eq!(panel.review.inspect()["before"], true);
    let dest = parent.join("result.png");
    let output = send(&json!({"op":HIGH_EXPORT,"job":job,
            "expected_sha256":r["result"]["sha256"],"destination":dest}));
    panel.update(&output, &ctx, &cfg);
    assert_eq!(panel.saved.as_deref().map(Path::new), Some(dest.as_path()));
    assert_eq!(
        fs::read(&dest).unwrap(),
        fs::read(job.join("preview.png")).unwrap()
    );
    assert!(panel.background.is_none());
    let saved = image::open(&dest).unwrap().into_rgb8();
    assert_eq!(saved.dimensions(), (120, 100));
    assert_eq!(saved.get_pixel(5, 5).0, [20, 40, 60]); // explicit protected rectangle
    assert_eq!(saved.get_pixel(105, 50).0, [20, 40, 60]); // black mask
    assert_eq!(saved.get_pixel(40, 50).0, [70, 70, 80]); // adopted candidate area
    fs::remove_dir_all(&parent).unwrap();
}

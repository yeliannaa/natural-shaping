use super::*;
use egui::{Pos2, Rect, pos2, vec2};

fn frame(ctx: &egui::Context, panel: &mut HarmonyPanel, events: Vec<egui::Event>) {
    let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 900.0))), events, ..Default::default() };
    let mut output = ctx.run_ui(input, |ui| panel.full_comparison_ui(ui));
    output.textures_delta.clear();
}

fn click_review(ctx: &egui::Context, panel: &mut HarmonyPanel) {
    frame(ctx, panel, vec![]);
    let r = panel.controls["review_handoff_rect"].as_array().expect("review button rect");
    let point = pos2(((r[0].as_f64().unwrap()+r[2].as_f64().unwrap())/2.0) as f32,
                     ((r[1].as_f64().unwrap()+r[3].as_f64().unwrap())/2.0) as f32);
    let mouse = |pressed| egui::Event::PointerButton { pos: point, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    frame(ctx, panel, vec![egui::Event::PointerMoved(point), mouse(true)]);
    frame(ctx, panel, vec![mouse(false)]);
}

fn comparison(ctx: &egui::Context) -> HarmonyPanel {
    let mut panel = HarmonyPanel::default();
    panel.sync("project", "base", [2,2]);
    panel.preview_version = "candidate".into();
    let texture = ctx.load_texture("handoff", egui::ColorImage::filled([2,2], Color32::WHITE), egui::TextureOptions::LINEAR);
    panel.sync_comparison("candidate", "base", Some(&texture), Some(&texture));
    assert!(panel.open_loaded_comparison());
    panel
}

#[test]
fn comparison_button_emits_one_bound_intent_without_accepting_or_adopting() {
    let ctx = egui::Context::default();
    let mut panel = comparison(&ctx);
    click_review(&ctx, &mut panel);
    assert_eq!(panel.take_tab().as_deref(), Some("review"));
    assert_eq!(panel.take_review_handoff(), Some(ReviewHandoff { project:"project".into(), base:"base".into(), candidate:"candidate".into() }));
    assert!(panel.take_review_handoff().is_none());
    assert!(panel.take_tab().is_none());
}

#[test]
fn invalid_comparison_does_not_navigate_and_changed_scope_drops_handoff() {
    let ctx = egui::Context::default();
    let mut panel = comparison(&ctx);
    panel.base.clear();
    click_review(&ctx, &mut panel);
    assert!(panel.take_tab().is_none());
    assert!(panel.take_review_handoff().is_none());
    assert!(panel.error && panel.message.contains("不可核验"));

    let mut panel = comparison(&ctx);
    click_review(&ctx, &mut panel);
    panel.sync("other-project", "base", [2,2]);
    assert!(panel.take_review_handoff().is_none());
    assert!(panel.take_tab().is_none());

    let mut panel = comparison(&ctx);
    click_review(&ctx, &mut panel);
    panel.sync_comparison("candidate", "wrong-base", None, None);
    assert!(panel.take_review_handoff().is_none());
    assert!(panel.take_tab().is_none());

    let mut panel = comparison(&ctx);
    click_review(&ctx, &mut panel);
    panel.sync_comparison("candidate", "base", None, None);
    assert!(panel.take_review_handoff().is_none());
    assert!(panel.take_tab().is_none());
}

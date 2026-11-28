//! No-window events through the real Harmony and Workbench UI paths.
use super::*;
use egui::{Pos2, Rect, pos2};

fn fixture(ctx: &egui::Context, op: &str) -> Workbench {
    let mut w=Workbench::default();
    w.project="synthetic-project".into();w.loaded_project=w.project.clone();w.tab="harmony".into();
    w.status=json!({"project_path":w.project,"project_id":"synthetic-id","current_version":"base",
        "versions":[{"id":"base","parent_id":null,"image_path":"base.png","image":{"width":2,"height":2,"sha256":"a".repeat(64)}},
                    {"id":"candidate","parent_id":"base","image_path":"candidate.png","image":{"width":2,"height":2,"sha256":"b".repeat(64)},"reviews":{"visual":{"state":"pending"},"user":{"state":"pending"}}}]});
    w.selected_version="base".into();w.preview_version="candidate".into();w.compare_base_version="base".into();
    w.preview_paths=["base.png".into(),"candidate.png".into()];
    let before=ctx.load_texture("test-before",egui::ColorImage::filled([2,2],Color32::BLACK),egui::TextureOptions::LINEAR);
    let after=ctx.load_texture("test-after",egui::ColorImage::filled([2,2],Color32::WHITE),egui::TextureOptions::LINEAR);
    w.textures=[Some(before),Some(after)];w.harmony.sync(&w.project,"base",[2,2]);
    w.harmony.completed(op,&json!({"result":{"version":{"id":"candidate"}}}),vec![],ctx);
    w.harmony.sync_comparison("candidate","base",w.textures[0].as_ref(),w.textures[1].as_ref());
    assert!(w.harmony.open_loaded_comparison());w
}
fn frame(ctx:&egui::Context,w:&mut Workbench,events:Vec<egui::Event>) {
    let input=egui::RawInput{screen_rect:Some(Rect::from_min_size(Pos2::ZERO,vec2(1200.0,900.0))),events,..Default::default()};
    let mut result=ctx.run_ui(input,|ui|w.harmony_ui(ui,ctx));result.textures_delta.clear();
}
fn click(ctx:&egui::Context,w:&mut Workbench) {
    frame(ctx,w,vec![]);
    let state=w.harmony.inspect();let r=state["controls"]["review_handoff_rect"].as_array().expect("review control");
    let p=pos2(((r[0].as_f64().unwrap()+r[2].as_f64().unwrap())/2.0) as f32,((r[1].as_f64().unwrap()+r[3].as_f64().unwrap())/2.0) as f32);
    let button=|pressed|egui::Event::PointerButton{pos:p,button:egui::PointerButton::Primary,pressed,modifiers:egui::Modifiers::NONE};
    frame(ctx,w,vec![egui::Event::PointerMoved(p),button(true)]);frame(ctx,w,vec![button(false)]);
}

#[test]
fn egui_handoff_preselects_light_and_non_light_candidates_without_side_effects() {
    for op in ["lighting_preview","registration_preview"] {
        let ctx=egui::Context::default();let mut w=fixture(&ctx,op);let status=w.status.clone();
        click(&ctx,&mut w);
        assert_eq!(w.tab,"review","{op}");assert_eq!(w.selected_version,"candidate");
        assert_eq!(w.compare_base_version,"base");assert_eq!(w.preview_version,"candidate");
        assert_eq!(w.status,status);assert!(w.pending.is_none());assert!(w.actions.is_empty());
        assert_eq!(w.current(),"base");assert!(!w.error);
    }
}

#[test]
fn egui_handoff_rejects_unverified_sources_and_preserves_existing_selection() {
    for case in ["project", "parent", "source-path", "candidate-path", "candidate-hash", "dimensions", "selected"] {
        let ctx=egui::Context::default();let mut w=fixture(&ctx,"registration_preview");
        match case {
            "project"=>w.status["project_path"]=json!("other"),
            "parent"=>w.status["versions"][1]["parent_id"]=json!("other"),
            "source-path"=>w.preview_paths[0]="old.png".into(),
            "candidate-path"=>w.preview_paths[1]="old.png".into(),
            "candidate-hash"=>w.status["versions"][1]["image"]["sha256"]=json!("bad"),
            "dimensions"=>w.status["versions"][1]["image"]["width"]=json!(3),
            "selected"=>w.selected_version="another-version".into(),
            _=>unreachable!(),
        }
        let selection=w.selected_version.clone();let status=w.status.clone();click(&ctx,&mut w);
        assert_eq!(w.tab,"harmony","{case}");assert_eq!(w.selected_version,selection,"{case}");
        assert_eq!(w.status,status,"{case}");assert!(w.pending.is_none(),"{case}");assert!(w.error,"{case}");
    }
}

#[test]
fn ordinary_review_navigation_does_not_preselect_candidate() {
    let ctx=egui::Context::default();let mut w=fixture(&ctx,"registration_preview");
    w.invoke("naturalShaping.review",Value::Null,&ctx).unwrap();
    assert_eq!(w.tab,"review");assert_eq!(w.selected_version,"base");assert!(w.pending.is_none());
}

#[test]
fn review_handoff_accepts_real_thumbnail_dimensions_for_large_panorama() {
    // Image 0.25 rounds the fitted dimensions. Check against the actual
    // thumbnail implementation rather than only a duplicated arithmetic test.
    let actual=image::DynamicImage::new_luma8(9000,2000).thumbnail(PREVIEW_MAX_EDGE,PREVIEW_MAX_EDGE);
    assert_eq!([actual.width() as usize,actual.height() as usize],[8192,1820]);
    assert_eq!(preview_dimensions_for_source([9000,2000]),Some([actual.width() as usize,actual.height() as usize]));
    assert_eq!(preview_dimensions_for_source([2000,9000]),Some([1820,8192]));
    assert_eq!(preview_dimensions_for_source([128,96]),Some([128,96]));
    assert_eq!(preview_dimensions_for_source([0,96]),None);

    let ctx=egui::Context::default();
    // A window integration reports its actual GPU limit; the no-window test
    // must declare that 8192-wide textures are supported by this fixture.
    let mut setup=ctx.run_ui(egui::RawInput{max_texture_side:Some(8192),..Default::default()}, |_| {});
    setup.textures_delta.clear();
    let mut w=fixture(&ctx,"lighting_preview");
    for index in 0..2 {w.status["versions"][index]["image"]["width"]=json!(9000);w.status["versions"][index]["image"]["height"]=json!(2000);}
    let before=ctx.load_texture("large-before",egui::ColorImage::filled([8192,1820],Color32::BLACK),egui::TextureOptions::LINEAR);
    let after=ctx.load_texture("large-after",egui::ColorImage::filled([8192,1820],Color32::WHITE),egui::TextureOptions::LINEAR);
    w.textures=[Some(before),Some(after)];let status=w.status.clone();click(&ctx,&mut w);
    assert_eq!(w.tab,"review");assert_eq!(w.selected_version,"candidate");assert_eq!(w.status,status);
    assert!(w.pending.is_none());assert!(w.actions.is_empty());
}

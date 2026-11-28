//! Workbench-level pointer tests for the explicit seven-value copy.
//! All projects, pixels, and mask names below are synthetic in-memory data.
use super::*;

const ZONES: &str = r#"[{"id":"face","role":"face","rect":[10,12,30,40],"mask_id":"harmony-mask","parameters":{"shadows":0.2}}]"#;

fn tones(warmth: f64) -> Value {
    json!({"exposure":0.12,"shadows":0.1,"highlights":0.0,"contrast":0.0,
        "warmth":warmth,"tint":0.0,"saturation":0.0})
}

fn neutral() -> Value {
    json!({"exposure":0.0,"shadows":0.0,"highlights":0.0,"contrast":0.0,
        "warmth":0.0,"tint":0.0,"saturation":0.0})
}

fn workbench(ctx: &egui::Context) -> Workbench {
    let mut w=Workbench::default();
    w.project="project".into();w.loaded_project="project".into();
    w.status=json!({"project_path":"project","project_id":"id-a","current_version":"v1","versions":[{"id":"v1","image":{"width":128,"height":96,"sha256":"a".repeat(64)}}]});
    w.selected_version="v1".into();
    w.preview_version="existing-canvas".into();w.preview_paths[1]="existing-canvas.png".into();
    w.textures[1]=Some(ctx.load_texture("synthetic-canvas",egui::ColorImage::filled([2,2],egui::Color32::WHITE),egui::TextureOptions::LINEAR));
    w.fast.sync_with_source("project","v1",[128,96],Some(("id-a".into(),"a".repeat(64))));
    w.fast.apply_workflow_tone(&tones(-0.55),"portrait");
    w.fast.test_current_photo_scope([5,6,30,40],"fast-mask");
    w.fast.test_existing_preview(ctx);
    w.harmony.sync("project","v1",[128,96]);
    w.harmony.test_copy_seed(ZONES,neutral(),"existing-harmony-preview","portrait");
    w
}

fn frame(ctx: &egui::Context,w: &mut Workbench,events: Vec<egui::Event>) {
    let input=egui::RawInput{screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(1400.0,1800.0))),events,..Default::default()};
    let mut output=ctx.run_ui(input,|ui|w.harmony_ui(ui,ctx));output.textures_delta.clear();
}

fn click_copy(ctx:&egui::Context,w:&mut Workbench) {
    frame(ctx,w,vec![]);
    let state=w.harmony.inspect();
    let r=state["controls"]["copy_fast_tones_rect"].as_array().expect("copy control must be visible");
    let pos=egui::pos2(((r[0].as_f64().unwrap()+r[2].as_f64().unwrap())/2.0) as f32,
                       ((r[1].as_f64().unwrap()+r[3].as_f64().unwrap())/2.0) as f32);
    let mouse=|pressed|egui::Event::PointerButton{pos,button:egui::PointerButton::Primary,pressed,modifiers:egui::Modifiers::NONE};
    frame(ctx,w,vec![egui::Event::PointerMoved(pos),mouse(true)]);
    frame(ctx,w,vec![mouse(false)]);
}

fn choose_fast_finishing(ctx:&egui::Context,w:&mut Workbench) {
    w.retouch_view="fast".into();
    let frame=|w:&mut Workbench,events| {
        let input=egui::RawInput{screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(1400.0,1800.0))),events,..Default::default()};
        let mut output=ctx.run_ui(input,|ui|w.retouch_ui(ui,ctx));output.textures_delta.clear();
    };
    frame(w,vec![]);
    let state=w.fast.inspect();let r=state["controls"]["kind_finishing_rect"].as_array().expect("Fast finishing control");
    let pos=egui::pos2(((r[0].as_f64().unwrap()+r[2].as_f64().unwrap())/2.0) as f32,
                       ((r[1].as_f64().unwrap()+r[3].as_f64().unwrap())/2.0) as f32);
    let mouse=|pressed|egui::Event::PointerButton{pos,button:egui::PointerButton::Primary,pressed,modifiers:egui::Modifiers::NONE};
    frame(w,vec![egui::Event::PointerMoved(pos),mouse(true)]);frame(w,vec![mouse(false)]);
    assert_eq!(w.fast.workflow_identity()["kind"],"finishing");
}

fn visit_fast_without_edit(ctx:&egui::Context,w:&mut Workbench) {
    w.retouch_view="fast".into();
    let input=egui::RawInput{screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(1400.0,1800.0))),..Default::default()};
    let mut output=ctx.run_ui(input,|ui|w.retouch_ui(ui,ctx));output.textures_delta.clear();
}

fn finish_favorite_load(ctx:&egui::Context,w:&mut Workbench,status:Value,source:(String,String),warmth:f64) {
    let preset=json!({"id":"synthetic-favorite","label":"synthetic","subject_kind":"portrait",
        "recipe":{"mode":"natural","scope":"local","prompt":"synthetic light","protect":[],"risks":[],"feather":3.0,"opacity":0.8,
            "alignment":{"dx":0,"dy":0,"scale":1},"tone":{"enabled":false,"strength":0.5,"max_shift":16.0}},"parameters":tones(warmth)});
    w.workflow.test_favorite_pending("project","v1","portrait");
    w.busy_label="workflow_preset_favorite_load".into();
    w.pending_workflow_draft=Some((w.quality.workflow_draft_identity(),w.fast.workflow_identity()));
    w.pending_workflow_source=Some(source);
    let (sender,receiver)=std::sync::mpsc::channel();
    sender.send(Ok(Completed{project:"project".into(),expected_version:"v1".into(),status:Some(status),response:json!({"result":{"preset":preset}}),..Default::default()})).unwrap();
    w.pending=Some(receiver);w.tick(ctx);
}

#[test]
fn copy_fast_seven_values_by_actual_click_preserves_photo_scope_and_equal_preview() {
    let ctx=egui::Context::default();let mut w=workbench(&ctx);
    let fast_before=w.fast.inspect();let canvas_texture=w.textures[1].as_ref().unwrap().id();
    assert_eq!(fast_before["displayable"],true);assert_eq!(fast_before["preview_path"],"synthetic-fast-preview.png");
    click_copy(&ctx,&mut w);
    let actual=w.harmony.inspect();
    assert_eq!(actual["global_parameters"],tones(-0.55));
    assert_eq!(actual["zones_json"],ZONES);
    assert_eq!(actual["preview_version"],"", "changed Harmony parameters must invalidate its own preview");
    assert_eq!(w.fast.inspect(),fast_before, "Fast ROI, mask, parameters and its preview remain intact");
    assert_eq!(w.preview_version,"existing-canvas");assert_eq!(w.preview_paths[1],"existing-canvas.png");
    assert_eq!(w.textures[1].as_ref().unwrap().id(),canvas_texture);
    assert_eq!(w.current(),"v1");assert_eq!(w.selected_version,"v1");assert!(w.pending.is_none());

    w.harmony.test_copy_seed(ZONES,tones(-0.55),"new-harmony-preview","portrait");
    click_copy(&ctx,&mut w);
    let same=w.harmony.inspect();
    assert_eq!(same["global_parameters"],tones(-0.55));assert_eq!(same["zones_json"],ZONES);
    assert_eq!(same["preview_version"],"new-harmony-preview", "equal values must retain the preview");
    assert_eq!(w.fast.inspect(),fast_before);

    // The figurine category may use the same color numbers without invoking
    // any geometry or transferring the portrait category implicitly.
    let mut figure=workbench(&ctx);
    figure.fast.apply_workflow_tone(&tones(-0.55),"figurine");
    figure.harmony.test_copy_seed(ZONES,neutral(),"figure-preview","figurine");
    click_copy(&ctx,&mut figure);
    assert_eq!(figure.harmony.inspect()["global_parameters"],tones(-0.55));
    assert_eq!(figure.harmony.inspect()["zones_json"],ZONES);
}

#[test]
fn copy_fast_seven_values_rejects_stale_scope_busy_wrong_subject_and_invalid_values() {
    for scenario in ["selected-version","loaded-project","status-project","missing-project-id","missing-version","duplicate-version","missing-hash","invalid-hash","dimension-mismatch","replaced-project-id","replaced-source-hash","fast-project","fast-base","fast-kind","host-busy","pending","subject","invalid"] {
        let ctx=egui::Context::default();let mut w=workbench(&ctx);
        let mut held_sender=None;
        match scenario {
            "selected-version" => w.selected_version="other".into(),
            "loaded-project" => w.loaded_project="other-project".into(),
            "status-project" => w.status["project_path"]=json!("other-project"),
            "missing-project-id" => {w.status.as_object_mut().unwrap().remove("project_id");},
            "missing-version" => w.status["versions"]=json!([]),
            "duplicate-version" => {let copy=w.status["versions"][0].clone();w.status["versions"].as_array_mut().unwrap().push(copy);},
            "missing-hash" => {w.status["versions"][0]["image"].as_object_mut().unwrap().remove("sha256");},
            "invalid-hash" => w.status["versions"][0]["image"]["sha256"]=json!("g".repeat(64)),
            "dimension-mismatch" => w.status["versions"][0]["image"]["width"]=json!(129),
            "replaced-project-id" => {w.status["project_id"]=json!("id-b");visit_fast_without_edit(&ctx,&mut w);assert_eq!(w.fast.workflow_source_identity(),Some(&("id-a".into(),"a".repeat(64))));},
            "replaced-source-hash" => {w.status["versions"][0]["image"]["sha256"]=json!("b".repeat(64));visit_fast_without_edit(&ctx,&mut w);assert_eq!(w.fast.workflow_source_identity(),Some(&("id-a".into(),"a".repeat(64))));},
            "fast-project" => {w.fast.sync_with_source("other-project","v1",[128,96],Some(("id-a".into(),"a".repeat(64))));w.fast.apply_workflow_tone(&tones(-0.55),"portrait");},
            "fast-base" => {w.fast.sync_with_source("project","v0",[128,96],Some(("id-a".into(),"a".repeat(64))));w.fast.apply_workflow_tone(&tones(-0.55),"portrait");},
            "fast-kind" => choose_fast_finishing(&ctx,&mut w),
            "host-busy" => w.host_busy=true,
            "pending" => {let (sender,receiver)=std::sync::mpsc::channel();held_sender=Some(sender);w.pending=Some(receiver);},
            "subject" => w.fast.apply_workflow_tone(&tones(-0.55),"figurine"),
            "invalid" => {let mut invalid=tones(-0.55);invalid["exposure"]=json!(9.0);w.fast.apply_workflow_tone(&invalid,"portrait");},
            _=>unreachable!(),
        }
        let fast_before=w.fast.inspect();let before=w.harmony.inspect();
        click_copy(&ctx,&mut w);
        let after=w.harmony.inspect();
        assert_eq!(after["global_parameters"],before["global_parameters"],"{scenario}");
        assert_eq!(after["zones_json"],before["zones_json"],"{scenario}");
        assert_eq!(after["preview_version"],before["preview_version"],"{scenario}");
        assert_eq!(w.fast.inspect(),fast_before,"{scenario}");
        assert_eq!(w.preview_version,"existing-canvas","{scenario}");
        drop(held_sender);
    }
}

#[test]
fn favorite_tick_binds_source_and_same_version_replacement_needs_explicit_reload() {
    for scenario in ["project-id","source-hash"] {
        let ctx=egui::Context::default();let mut w=workbench(&ctx);
        // Model an explicitly requested favorite load and its local reply.
        let initial=w.status.clone();
        finish_favorite_load(&ctx,&mut w,initial,("id-a".into(),"a".repeat(64)),-0.35);
        assert!(!w.error,"initial explicit load: {}",w.message);
        assert_eq!(w.fast.workflow_source_identity(),Some(&("id-a".into(),"a".repeat(64))));
        click_copy(&ctx,&mut w);assert_eq!(w.harmony.inspect()["global_parameters"]["warmth"],-0.35);

        let mut replacement=w.status.clone();
        let (new_id,new_hash)=if scenario=="project-id" {("id-b","a".repeat(64))} else {("id-a","b".repeat(64))};
        replacement["project_id"]=json!(new_id);replacement["versions"][0]["image"]["sha256"]=json!(new_hash);
        w.status=replacement.clone();
        w.harmony.test_copy_seed(ZONES,neutral(),"preserve-after-replacement","portrait");
        visit_fast_without_edit(&ctx,&mut w);
        assert_eq!(w.fast.workflow_source_identity(),Some(&("id-a".into(),"a".repeat(64))),"{scenario}");
        let prior=w.fast.inspect();click_copy(&ctx,&mut w);
        assert_eq!(w.harmony.inspect()["global_parameters"],neutral(),"{scenario}");
        assert_eq!(w.harmony.inspect()["preview_version"],"preserve-after-replacement","{scenario}");
        assert_eq!(w.fast.inspect(),prior,"{scenario}");

        finish_favorite_load(&ctx,&mut w,replacement,(new_id.into(),new_hash.clone()),-0.7);
        assert!(!w.error,"explicit reload on {scenario}: {}",w.message);
        assert_eq!(w.fast.workflow_source_identity(),Some(&(new_id.into(),new_hash)));
        click_copy(&ctx,&mut w);assert_eq!(w.harmony.inspect()["global_parameters"]["warmth"],-0.7,"{scenario}");
        assert_eq!(w.harmony.inspect()["zones_json"],ZONES);
    }
}

#[test]
fn favorite_tick_rejects_same_version_source_replaced_during_request() {
    for scenario in ["project-id","source-hash"] {
        let ctx=egui::Context::default();let mut w=workbench(&ctx);
        let fast_before=w.fast.inspect();let quality_before=w.quality.workflow_draft_identity();let status_before=w.status.clone();
        let mut returned=status_before.clone();
        if scenario=="project-id" {returned["project_id"]=json!("id-b");}
        else {returned["versions"][0]["image"]["sha256"]=json!("b".repeat(64));}
        finish_favorite_load(&ctx,&mut w,returned,("id-a".into(),"a".repeat(64)),-0.7);
        assert!(w.error,"{scenario}: changed source in otherwise self-consistent response must be rejected");
        assert_eq!(w.fast.inspect(),fast_before,"{scenario}");assert_eq!(w.quality.workflow_draft_identity(),quality_before,"{scenario}");
        assert_eq!(w.status,status_before,"{scenario}");assert_eq!(w.harmony.inspect()["zones_json"],ZONES,"{scenario}");
        assert_eq!(w.harmony.inspect()["preview_version"],"existing-harmony-preview","{scenario}");
    }
}

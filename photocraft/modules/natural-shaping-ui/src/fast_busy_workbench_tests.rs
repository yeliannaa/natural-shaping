//! Exercise the real Workbench::show outer enablement, not only the child panel.
use super::*;

fn fixture(label:&str,host_busy:bool)->(Workbench,std::sync::mpsc::Sender<Result<Completed,String>>) {
    let mut w=Workbench::default();
    w.visible=true;w.tab="retouch".into();w.retouch_view="fast".into();
    w.project="project".into();w.loaded_project=w.project.clone();w.selected_version="v1".into();
    w.status=json!({"project_path":"project","project_id":"project-id","current_version":"v1",
        "versions":[{"id":"v1","image":{"width":800,"height":600,"sha256":"a".repeat(64)}}]});
    w.host_busy=host_busy;w.busy_label=label.into();
    let(tx,rx)=mpsc::channel();w.pending=Some(rx);(w,tx)
}
fn frame(ctx:&egui::Context,w:&mut Workbench,events:Vec<egui::Event>) {
    let input=egui::RawInput{screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(1800.0,1200.0))),events,..Default::default()};
    let mut output=ctx.run_ui(input,|ui|w.show(ui.ctx(),None));output.textures_delta.clear();
}
fn point(state:&Value,key:&str,offset:f32)->egui::Pos2 {
    let r=state["controls"][key].as_array().expect("control rect");
    egui::pos2(r[0].as_f64().unwrap() as f32+offset,((r[1].as_f64().unwrap()+r[3].as_f64().unwrap())/2.0) as f32)
}
fn mouse(pos:egui::Pos2,pressed:bool)->egui::Event {
    egui::Event::PointerButton{pos,button:egui::PointerButton::Primary,pressed,modifiers:egui::Modifiers::NONE}
}
fn click(ctx:&egui::Context,w:&mut Workbench,pos:egui::Pos2) {
    frame(ctx,w,vec![egui::Event::PointerMoved(pos),mouse(pos,true)]);frame(ctx,w,vec![mouse(pos,false)]);
}

#[test]
fn workbench_only_allows_sliders_during_its_own_pending_fast_preview() {
    for (operation,host,expected) in [("fast_preview",false,true),("status",false,false),("fast_preview",true,false)] {
        let ctx=egui::Context::default();let(mut w,_pending)=fixture(operation,host);
        frame(&ctx,&mut w,vec![]);frame(&ctx,&mut w,vec![]);
        let before=w.fast.inspect();let slider=point(&before,"tone_exposure_rect",20.0);
        let clip=before["controls"]["panel_clip_rect"].as_array().unwrap();
        assert!(slider.x>=clip[0].as_f64().unwrap() as f32 && slider.x<=clip[2].as_f64().unwrap() as f32
            && slider.y>=clip[1].as_f64().unwrap() as f32 && slider.y<=clip[3].as_f64().unwrap() as f32,
            "test slider is outside the workbench viewport: {slider:?}, {clip:?}");
        click(&ctx,&mut w,slider);
        let after=w.fast.inspect();
        assert_eq!(after["adjustments"]["exposure"]!=before["adjustments"]["exposure"],expected,"{operation} host={host}");
        assert_eq!(w.pending.is_some(),true);
        let live=point(&after,"live_rect",10.0);click(&ctx,&mut w,live);
        assert_eq!(w.fast.inspect()["live"],before["live"],"automatic mode must remain disabled while busy");
        let finishing=point(&after,"kind_finishing_rect",10.0);click(&ctx,&mut w,finishing);
        assert_eq!(w.fast.inspect()["kind"],"tone","mode must stay locked while busy");
        let r=w.retouch_controls["finishing_tab_rect"].as_array().unwrap();
        let tab=egui::pos2(((r[0].as_f64().unwrap()+r[2].as_f64().unwrap())/2.0) as f32,((r[1].as_f64().unwrap()+r[3].as_f64().unwrap())/2.0) as f32);
        click(&ctx,&mut w,tab);assert_eq!(w.retouch_view,"fast","subpage must stay locked while busy");
    }
}

#[test]
fn workbench_discards_old_preview_after_slider_changes_while_busy() {
    let ctx=egui::Context::default();let(mut w,pending)=fixture("fast_preview",false);
    frame(&ctx,&mut w,vec![]);frame(&ctx,&mut w,vec![]);
    let before=w.fast.inspect();let slider=point(&before,"tone_exposure_rect",20.0);
    click(&ctx,&mut w,slider);
    let changed=w.fast.inspect();
    assert!(changed["revision"].as_u64().unwrap()>before["revision"].as_u64().unwrap());
    assert_ne!(changed["adjustments"]["exposure"],before["adjustments"]["exposure"]);
    let old=before["revision"].as_u64().unwrap();
    let old_response=json!({"result":{"status":"ready","session_id":before["session_id"],"revision":old,
        "current_revision":old,"source_version":"v1","displayable":true,"preview_path":"old.png","size":[1,1]}});
    let old_pixels=PreviewPixels{slot:0,path:"old.png".into(),width:1,height:1,pixels:vec![0,0,0,255]};
    pending.send(Ok(Completed{project:"project".into(),expected_version:"v1".into(),status:Some(w.status.clone()),
        response:old_response,fast_previews:vec![("fast-preview".into(),old_pixels)],..Default::default()})).unwrap();
    w.tick(&ctx);
    let after=w.fast.inspect();assert_eq!(after["adjustments"],changed["adjustments"]);
    assert_eq!(after["revision"],changed["revision"]);assert_eq!(after["displayable"],false);
    assert!(w.pending.is_none());
}

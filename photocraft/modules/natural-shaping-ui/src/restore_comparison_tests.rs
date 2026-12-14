use super::*;

fn status() -> Value {
    json!({"schema_version":1,"project_path":"project","project_id":"pid","current_version":"base","source":{"sha256":"c".repeat(64)},
        "versions":[{"id":"base","parent_id":null,"image_path":"base.png","image":{"width":2,"height":2,"sha256":"a".repeat(64)}},
                    {"id":"candidate","parent_id":"base","image_path":"candidate.png","image":{"width":2,"height":2,"sha256":"b".repeat(64)},"reviews":{"technical":{"state":"passed"}}}]})
}
fn fixture(ctx:&egui::Context)->(Workbench,RestoreComparisonScope) {
    let mut w=Workbench::default();w.project="project".into();w.loaded_project="project".into();w.tab="harmony".into();
    w.status=status();w.selected_version="candidate".into();w.compare_base_version="prior-base".into();
    w.preview_version="prior-preview".into();w.preview_paths=["prior-a".into(),"prior-b".into()];
    let texture=ctx.load_texture("existing",egui::ColorImage::filled([2,2],Color32::RED),egui::TextureOptions::LINEAR);
    w.textures=[Some(texture.clone()),Some(texture)];w.harmony.sync("project","base",[2,2]);
    w.harmony.test_copy_seed("[]",json!({"warmth":0.25}),"prior-preview","figurine");
    let mut scope=comparison_restore_scope(&w.status,&w.project,&w.selected_version).unwrap();
    scope.draft=w.harmony.restore_draft_identity();scope.tab=w.tab.clone();(w,scope)
}
fn pixels(slot:usize,path:&str)->PreviewPixels {
    PreviewPixels {slot,path:path.into(),width:2,height:2,pixels:vec![255;16]}
}
fn result()->Completed {
    let st=status();Completed {response:json!({"ok":true,"result":st.clone()}),status:Some(st),project:"project".into(),
        preview_version:"candidate".into(),previews:vec![pixels(0,"base.png"),pixels(1,"candidate.png")],..Default::default()}
}
fn submit(w:&mut Workbench,scope:RestoreComparisonScope,done:Completed,ctx:&egui::Context) {
    let(tx,rx)=mpsc::channel();tx.send(Ok(done)).unwrap();w.pending=Some(rx);w.pending_restore_comparison=Some(scope);w.busy_label="status".into();w.tick(ctx);
}

#[test]
fn reload_restores_only_direct_child_comparison_without_modifying_drafts_or_status() {
    let ctx=egui::Context::default();let(mut w,scope)=fixture(&ctx);let st=w.status.clone();
    let global=w.harmony.inspect()["global_parameters"].clone();let zones=w.harmony.inspect()["zones_json"].clone();
    submit(&mut w,scope,result(),&ctx);
    assert!(!w.error);assert!(w.harmony.is_comparison());assert_eq!(w.harmony.test_full_blend(),1.0);
    assert_eq!(w.preview_version,"candidate");assert_eq!(w.compare_base_version,"base");assert_eq!(w.selected_version,"candidate");
    assert_eq!(w.preview_paths,["base.png","candidate.png"]);assert_eq!(w.status,st);
    assert_eq!(w.harmony.inspect()["global_parameters"],global);assert_eq!(w.harmony.inspect()["zones_json"],zones);
    assert!(w.pending.is_none() && w.actions.is_empty());assert_eq!(w.current(),"base");
}

#[test]
fn wrong_parent_project_sizes_and_duplicate_versions_are_rejected_before_loading() {
    for case in ["parent","project","dimensions","sha","duplicate","same","technical_pending","technical_missing"] {
        let mut st=status();let candidate=if case=="same" {"base"} else {"candidate"};
        match case {"parent"=>st["versions"][1]["parent_id"]=json!("old"),"project"=>st["project_id"]=Value::Null,
            "dimensions"=>st["versions"][1]["image"]["width"]=json!(3),"sha"=>st["versions"][1]["image"]["sha256"]=json!("bad"),
            "duplicate"=>{let v=st["versions"][1].clone();st["versions"].as_array_mut().unwrap().push(v);},
            "technical_pending"=>st["versions"][1]["reviews"]["technical"]["state"]=json!("pending"),
            "technical_missing"=>st["versions"][1]["reviews"]=Value::Null,_=>{}}
        assert!(comparison_restore_scope(&st,"project",candidate).is_none(),"{case}");
    }
}

#[test]
fn pending_or_missing_technical_review_disables_restore_button_without_starting_work() {
    for case in ["pending","missing"] {
        let ctx=egui::Context::default();let(mut w,_)=fixture(&ctx);
        if case=="pending" {w.status["versions"][1]["reviews"]["technical"]["state"]=json!("pending");}
        else {w.status["versions"][1]["reviews"]=Value::Null;}
        let frame=|w:&mut Workbench,events:Vec<egui::Event>| {
            let input=egui::RawInput{screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(1400.,1200.))),events,..Default::default()};
            let mut output=ctx.run_ui(input,|ui|w.harmony_ui(ui,&ctx));output.textures_delta.clear();
        };
        frame(&mut w,vec![]);let r=w.restore_comparison_rect.unwrap();let pos=egui::pos2((r[0]+r[2])/2.,(r[1]+r[3])/2.);
        let button=|pressed|egui::Event::PointerButton{pos,button:egui::PointerButton::Primary,pressed,modifiers:egui::Modifiers::NONE};
        frame(&mut w,vec![egui::Event::PointerMoved(pos),button(true)]);frame(&mut w,vec![button(false)]);
        assert!(w.pending.is_none() && w.pending_restore_comparison.is_none(),"{case}");assert!(!w.error,"{case}");assert!(w.actions.is_empty(),"{case}");
    }
}

#[test]
fn stale_responses_never_replace_existing_preview_or_current_draft() {
    for case in ["project","project_id","source_sha","candidate_sha","selected","tab","draft","returned_status","response","path","size","duplicate_pixels"] {
        let ctx=egui::Context::default();let(mut w,scope)=fixture(&ctx);let mut done=result();
        match case {
            "project"=>w.project="other".into(),"project_id"=>w.status["project_id"]=json!("other"),
            "source_sha"=>w.status["versions"][0]["image"]["sha256"]=json!("c".repeat(64)),
            "candidate_sha"=>w.status["versions"][1]["image"]["sha256"]=json!("c".repeat(64)),
            "selected"=>w.selected_version="other".into(),"tab"=>w.tab="quality".into(),
            "draft"=>w.harmony.test_copy_seed("[]",json!({"warmth":0.8}),"prior-preview","figurine"),
            "returned_status"=>done.status.as_mut().unwrap()["project_id"]=json!("other"),
            "response"=>done.response["result"]["versions"][1]["parent_id"]=json!("other"),
            "path"=>done.previews[1].path="other.png".into(),"size"=>done.previews[1].width=3,
            "duplicate_pixels"=>done.previews[1].slot=0,_=>unreachable!(),
        }
        let draft=w.harmony.restore_draft_identity();let selected=w.selected_version.clone();let before=w.status.clone();
        submit(&mut w,scope,done,&ctx);assert!(w.error,"{case}");assert_eq!(w.selected_version,selected,"{case}");
        assert_eq!(w.preview_version,"prior-preview","{case}");assert_eq!(w.preview_paths,["prior-a","prior-b"],"{case}");
        assert_eq!(w.compare_base_version,"prior-base","{case}");assert_eq!(w.status,before,"{case}");
        assert_eq!(w.harmony.restore_draft_identity(),draft,"{case}");assert!(!w.harmony.is_comparison(),"{case}");
    }
}

#[test]
fn observed_a_to_b_to_a_and_failed_read_never_restore_old_result() {
    let ctx=egui::Context::default();let(mut w,scope)=fixture(&ctx);let(tx,rx)=mpsc::channel();
    w.pending=Some(rx);w.pending_restore_comparison=Some(scope);w.status["project_id"]=json!("other");w.tick(&ctx);
    assert!(!w.pending_restore_comparison.as_ref().unwrap().valid);
    w.status=status();tx.send(Ok(result())).unwrap();w.tick(&ctx);assert!(w.error);assert!(!w.harmony.is_comparison());
    let(mut w,scope)=fixture(&ctx);let(tx,rx)=mpsc::channel();tx.send(Err("core error with path".into())).unwrap();
    w.pending=Some(rx);w.pending_restore_comparison=Some(scope);w.tick(&ctx);assert!(w.error);assert!(!w.message.contains("core error"));
}

#[test]
#[ignore = "requires an isolated synthetic project and the packaged frozen core"]
fn actual_button_loads_synthetic_project_from_frozen_core() {
    let root=std::env::var("RESTORE_COMPARISON_FIXTURE").unwrap();
    let core=std::env::var("RESTORE_COMPARISON_CORE").unwrap();
    let ctx=egui::Context::default();let mut w=Workbench::default();
    w.project=root.clone();w.loaded_project=root.clone();w.tab="harmony".into();w.visible=true;
    w.settings.core_executable=core;w.settings.project_root=root.clone();
    let status=run_core(&w.settings,&json!({"op":"status","project":root}),&Arc::new(AtomicBool::new(false))).unwrap();
    assert_eq!(status["ok"],true);w.status=status["result"].clone();
    let base=w.current();let candidate=w.versions().iter().find(|v|s(v,"parent_id")==base).map(|v|s(v,"id").to_owned()).unwrap();
    w.selected_version=candidate.clone();
    let dims=|v:&Value| [v["image"]["width"].as_u64().unwrap() as u32,v["image"]["height"].as_u64().unwrap() as u32];
    let d=dims(w.versions().iter().find(|v|s(v,"id")==base).unwrap());w.harmony.sync(&w.project,&base,d);
    let initial=w.status.clone();
    let frame=|w:&mut Workbench,events:Vec<egui::Event>| {
        let input=egui::RawInput{screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(1400.,1200.))),events,..Default::default()};
        let mut output=ctx.run_ui(input,|ui|w.harmony_ui(ui,&ctx));output.textures_delta.clear();
    };
    frame(&mut w,vec![]);let r=w.restore_comparison_rect.unwrap();let pos=egui::pos2((r[0]+r[2])/2.,(r[1]+r[3])/2.);
    let button=|pressed|egui::Event::PointerButton{pos,button:egui::PointerButton::Primary,pressed,modifiers:egui::Modifiers::NONE};
    frame(&mut w,vec![egui::Event::PointerMoved(pos),button(true)]);frame(&mut w,vec![button(false)]);
    assert!(w.pending_restore_comparison.is_some(),"restore button did not start: {}",w.message);
    let start=std::time::Instant::now();while w.pending.is_some() && start.elapsed()<std::time::Duration::from_secs(20) {
        std::thread::sleep(std::time::Duration::from_millis(20));w.tick(&ctx);
    }
    assert!(w.pending.is_none(),"timed out");assert!(!w.error,"{}",w.message);
    assert!(w.harmony.is_comparison());assert_eq!(w.preview_version,candidate);assert_eq!(w.compare_base_version,base);
    assert_eq!(w.status,initial);assert!(w.actions.is_empty());assert_eq!(w.current(),base);
}

fn copy_synthetic_tree(source:&Path,dest:&Path) {
    std::fs::create_dir_all(dest).unwrap();
    for entry in std::fs::read_dir(source).unwrap() {
        let entry=entry.unwrap();let target=dest.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {copy_synthetic_tree(&entry.path(),&target);} else {std::fs::copy(entry.path(),target).unwrap();}
    }
}
#[test]
#[ignore = "requires an isolated synthetic project and the packaged frozen core"]
fn frozen_core_rejects_same_size_replacement_and_manifest_only_edit() {
    let root=PathBuf::from(std::env::var("RESTORE_COMPARISON_FIXTURE").unwrap());
    let core=std::env::var("RESTORE_COMPARISON_CORE").unwrap();
    for case in ["image","manifest","technical_pending"] {
        let nonce=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir=std::env::temp_dir().join(format!("natural-shaping-restore-{case}-{nonce}"));
        copy_synthetic_tree(&root,&dir);
        let project=dir.to_string_lossy().into_owned();
        let settings = Settings {
            core_executable: core.clone(),
            project_root: project.clone(),
            ..Default::default()
        };
        let cancelled=Arc::new(AtomicBool::new(false));
        let status=run_core(&settings,&json!({"op":"status","project":project}),&cancelled).unwrap()["result"].clone();
        let base=s(&status,"current_version");let candidate=status["versions"].as_array().unwrap().iter()
            .find(|v|s(v,"parent_id")==base).map(|v|s(v,"id").to_owned()).unwrap();
        let scope=comparison_restore_scope(&status,&project,&candidate).unwrap();
        assert!(run_restore_comparison_task(&settings,&scope,&cancelled).is_ok(),"baseline {case}");
        if case=="image" {
            image::RgbaImage::from_pixel(scope.native_size[0] as u32,scope.native_size[1] as u32,image::Rgba([17,23,42,255]))
                .save(&scope.paths[1]).unwrap();
            assert!(restore_read_verified_preview(&scope,1).is_err());
        } else if case=="manifest" {
            let manifest=dir.join("project.json");let raw=std::fs::read_to_string(&manifest).unwrap();
            let record:Value=serde_json::from_str(&raw).unwrap();
            let version=record["versions"].as_array().unwrap().iter().find(|v|s(v,"id")==candidate).unwrap();
            let before=format!("\"note\": {}",serde_json::to_string(&version["note"]).unwrap());
            let after="\"note\": \"manifest-only-forged-note\"";
            assert_eq!(raw.matches(&before).count(),1);std::fs::write(&manifest,raw.replacen(&before,after,1)).unwrap();
            // Status verifies only the current master, not this forged candidate.
            let after=run_core(&settings,&json!({"op":"status","project":project}),&cancelled);
            assert!(after.is_ok(),"status error after manifest-only edit: {after:?}");
        } else {
            let manifest=dir.join("project.json");let raw=std::fs::read_to_string(&manifest).unwrap();
            let start=raw.find(&format!("\"id\": \"{candidate}\"")).unwrap();
            let technical=start+raw[start..].find("\"technical\":").unwrap();
            let state=technical+raw[technical..].find("\"state\": \"passed\"").unwrap();
            let updated=format!("{}\"state\": \"pending\"{}",&raw[..state],&raw[state+"\"state\": \"passed\"".len()..]);
            std::fs::write(&manifest,updated).unwrap();
            assert!(run_core(&settings,&json!({"op":"status","project":project}),&cancelled).is_ok());
        }
        let manifest_after_tamper=std::fs::read(dir.join("project.json")).unwrap();
        assert!(run_restore_comparison_task(&settings,&scope,&cancelled).is_err(),"{case}");
        assert_eq!(std::fs::read(dir.join("project.json")).unwrap(),manifest_after_tamper,"{case}: review state changed");
        let temp_root=std::env::temp_dir().canonicalize().unwrap();let actual=dir.canonicalize().unwrap();
        assert_eq!(actual.parent(),Some(temp_root.as_path()));
        assert!(actual.file_name().unwrap().to_string_lossy().starts_with("natural-shaping-restore-"));
        std::fs::remove_dir_all(actual).unwrap();
    }
}

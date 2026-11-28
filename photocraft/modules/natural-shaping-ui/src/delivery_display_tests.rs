use super::*;

fn fixture(format:&str)->Workbench {
    let mut w=Workbench::default();
    w.project="project".into();w.loaded_project="project".into();w.selected_version="v1".into();w.last_delivery_completed=true;
    w.status=json!({"project_path":"project","project_id":"p1","current_version":"v1","versions":[{"id":"v1","image":{"width":2,"height":2,"sha256":"a".repeat(64)}}]});
    let dir=std::env::temp_dir().join("synthetic-delivery");
    let file=if format=="PSD" {"result.psd"} else {"v1.png"};
    let path=dir.join(file);let manifest_path=dir.join("manifest.json");
    w.busy_label=if format=="PSD" {"export_psd"} else {"export"}.into();
    w.last_response=json!({"ok":true,"result":{"directory":dir,"path":path,"manifest_path":manifest_path,
        "manifest":{"project_id":"p1","version_id":"v1","master_sha256":"a".repeat(64),"delivery_state":"candidate","format":format,"file":file}}});
    if format=="PSD" {w.last_response["result"]["psd_path"]=w.last_response["result"]["path"].clone();w.last_response["result"]["manifest"].as_object_mut().unwrap().remove("file");}
    w
}

#[test]
fn png_and_psd_real_response_shapes_show_candidate_or_final_path() {
    for format in ["PNG","PSD"] {
        let mut w=fixture(format);let path=s(&w.last_response["result"],"path");
        assert_eq!(completed_delivery_path(&w),Some((path,true)),"{format}");
        w.last_response["result"]["manifest"]["delivery_state"]=json!("accepted_final");
        assert_eq!(completed_delivery_path(&w).map(|(_,c)|c),Some(false),"{format}");
    }
}

#[test]
fn unrelated_failed_inflight_or_wrong_project_results_never_show_delivery_path() {
    for case in ["preview","status","inflight","host_busy","failed_response","project","loaded","project_id","version","hash","duplicate","directory","manifest_path","filename","wrong_op","wrong_state","not_completed","different_selection"] {
        let mut w=fixture("PNG");
        match case {
            "preview"=>{w.busy_label="preview".into();w.last_response=json!({"ok":true,"result":{"path":std::env::temp_dir().join("preview.png")}});},
            "status"=>w.busy_label="status".into(),
            "inflight"=>{let(_tx,rx)=mpsc::channel();w.pending=Some(rx);},"host_busy"=>w.host_busy=true,
            "failed_response"=>w.last_response["ok"]=json!(false),"project"=>w.project="other".into(),
            "loaded"=>w.loaded_project="other".into(),"project_id"=>w.last_response["result"]["manifest"]["project_id"]=json!("other"),
            "version"=>w.last_response["result"]["manifest"]["version_id"]=json!("other"),
            "hash"=>w.last_response["result"]["manifest"]["master_sha256"]=json!("b".repeat(64)),
            "duplicate"=>{let v=w.status["versions"][0].clone();w.status["versions"].as_array_mut().unwrap().push(v);},
            "directory"=>w.last_response["result"]["directory"]=json!(std::env::temp_dir().join("other")),
            "manifest_path"=>w.last_response["result"]["manifest_path"]=json!(std::env::temp_dir().join("other.json")),
            "filename"=>w.last_response["result"]["manifest"]["file"]=json!("other.png"),
            "wrong_op"=>w.busy_label="export_psd".into(),"wrong_state"=>w.last_response["result"]["manifest"]["delivery_state"]=json!("unknown"),
            "not_completed"=>w.last_delivery_completed=false,"different_selection"=>w.selected_version="other".into(),
            _=>unreachable!(),
        }
        assert!(completed_delivery_path(&w).is_none(),"{case}");
    }
}

fn request_scope(w:&Workbench)->DeliveryRequestScope {
    DeliveryRequestScope{project:"project".into(),project_id:"p1".into(),version:"v1".into(),
        destination:s(&w.last_response["result"],"directory").into(),format:"PNG".into(),accepted:false}
}

#[test]
fn switching_selected_version_hides_old_result_and_switching_back_shows_same_result() {
    let mut w=fixture("PNG");let path=s(&w.last_response["result"],"path").to_owned();
    w.status["versions"].as_array_mut().unwrap().push(json!({"id":"v2","image":{"sha256":"b".repeat(64)}}));
    assert_eq!(completed_delivery_path(&w),Some((path.as_str(),true)));
    w.selected_version="v2".into();assert!(completed_delivery_path(&w).is_none());
    w.selected_version="v1".into();assert_eq!(completed_delivery_path(&w),Some((path.as_str(),true)));
}

#[test]
fn successful_export_with_preview_warning_remains_visible_but_request_mismatch_does_not() {
    let ctx=egui::Context::default();
    for mismatch in [false,true] {
        let mut w=fixture("PNG");let mut scope=request_scope(&w);if mismatch {scope.version="other".into();}
        let response=w.last_response.clone();let status=w.status.clone();let(tx,rx)=mpsc::channel();
        tx.send(Ok(Completed{response,status:Some(status),project:"project".into(),preview_errors:vec!["预览超过 3200 万像素".into()],..Default::default()})).unwrap();
        w.pending=Some(rx);w.pending_delivery_request=Some(scope);w.last_delivery_completed=false;w.tick(&ctx);
        assert!(w.error,"preview warning should remain visible");
        assert_eq!(completed_delivery_path(&w).is_some(),!mismatch,"mismatch={mismatch}");
    }
}

#[test]
fn a_new_export_that_fails_before_start_never_revives_the_previous_path() {
    let ctx=egui::Context::default();let mut w=fixture("PNG");
    w.settings.core_executable="nonexistent-core".into();assert!(completed_delivery_path(&w).is_some());
    assert!(w.start(json!({"op":"export","project":"project","version_id":"v1","destination":"new"}),&ctx).is_err());
    assert!(!w.last_delivery_completed && completed_delivery_path(&w).is_none());
}

#[test]
fn export_completion_keeps_a_later_user_version_selection_and_preview() {
    let ctx=egui::Context::default();let mut w=fixture("PNG");let scope=request_scope(&w);
    w.status["versions"].as_array_mut().unwrap().push(json!({"id":"v2","image":{"width":2,"height":2,"sha256":"b".repeat(64)}}));
    w.selected_version="v2".into();w.preview_version="v2".into();w.preview_paths=["selected-base".into(),"selected-v2".into()];
    let texture=ctx.load_texture("selected-v2",egui::ColorImage::filled([2,2],Color32::RED),egui::TextureOptions::LINEAR);
    w.textures=[Some(texture.clone()),Some(texture)];let prior=w.textures[1].as_ref().unwrap().id();
    let response=w.last_response.clone();let status=w.status.clone();let(tx,rx)=mpsc::channel();
    let previews=vec![PreviewPixels{slot:0,path:"old-a".into(),width:2,height:2,pixels:vec![0;16]},
                      PreviewPixels{slot:1,path:"old-v1".into(),width:2,height:2,pixels:vec![0;16]}];
    tx.send(Ok(Completed{response,status:Some(status),project:"project".into(),preview_version:"v1".into(),previews,..Default::default()})).unwrap();
    w.pending=Some(rx);w.pending_delivery_request=Some(scope);w.last_delivery_completed=false;w.tick(&ctx);
    assert_eq!(w.selected_version,"v2");assert_eq!(w.preview_version,"v2");assert_eq!(w.preview_paths,["selected-base","selected-v2"]);
    assert_eq!(w.textures[1].as_ref().unwrap().id(),prior);assert!(completed_delivery_path(&w).is_none());
    w.selected_version="v1".into();assert!(completed_delivery_path(&w).is_some());
}

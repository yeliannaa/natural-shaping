//! Resolve a completed model task to one current-project candidate. Navigation
//! does not import, composite, select a mask, or adopt a version.
use serde_json::Value;
use super::{fast_source_snapshot, models::same_project, s};

fn sha256(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit())
}

pub(crate) fn target(task: &Value, project: &str, status: &Value) -> Option<(String, String)> {
    let task_id = s(task, "id");
    let job_id = s(task, "job_id");
    let candidate_id = s(task, "candidate_id");
    let base = s(task, "base_version");
    let base_sha = s(task, "base_sha256");
    let input_sha = s(task, "input_sha256");
    let output_sha = s(task, "output_sha256");
    if task_id.is_empty() || job_id.is_empty() || candidate_id.is_empty()
        || s(task, "status") != "succeeded" || task.get("stale").and_then(Value::as_bool) != Some(false)
        || !same_project(s(task, "project"), project)
        || !sha256(base_sha) || !sha256(input_sha) || !sha256(output_sha) {
        return None;
    }
    let (project_id, current_sha) = fast_source_snapshot(status, project, base)?;
    if project_id != s(task, "project_id") || !current_sha.eq_ignore_ascii_case(base_sha) {
        return None;
    }
    let jobs = status.get("jobs")?.as_array()?;
    let mut jobs = jobs.iter().filter(|job| s(job, "id") == job_id);
    let job = jobs.next()?;
    if jobs.next().is_some() || s(job, "base_version") != base
        || !s(job, "base_sha256").eq_ignore_ascii_case(base_sha)
        || !s(&job["input_image"], "sha256").eq_ignore_ascii_case(input_sha) {
        return None;
    }
    let candidates = status.get("candidates")?.as_array()?;
    let mut candidates = candidates.iter().filter(|candidate| s(candidate, "id") == candidate_id);
    let candidate = candidates.next()?;
    let candidate_sha = s(&candidate["image"], "sha256");
    if candidates.next().is_some() || s(candidate, "job_id") != job_id
        || s(candidate, "base_version") != base || !sha256(candidate_sha)
        || s(candidate, "note") != format!("generation:{task_id}:{output_sha}") {
        return None;
    }
    Some((job_id.into(), candidate_id.into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fixture() -> (Value, Value) {
        let base_sha = "a".repeat(64);
        let input_sha = "b".repeat(64);
        let output_sha = "c".repeat(64);
        let task = json!({"id":"t1","status":"succeeded","stale":false,"project":"p",
            "project_id":"p-id","base_version":"v1","base_sha256":base_sha,
            "input_sha256":input_sha,"output_sha256":output_sha,"job_id":"j1","candidate_id":"c1"});
        let status = json!({"project_path":"p","project_id":"p-id","current_version":"v1","source":{"sha256":"e".repeat(64)},
            "versions":[{"id":"v1","image":{"sha256":base_sha,"width":64,"height":64}}],
            "jobs":[{"id":"j1","base_version":"v1","base_sha256":base_sha,"input_image":{"sha256":input_sha}}],
            "candidates":[{"id":"c1","job_id":"j1","base_version":"v1","image":{"sha256":"d".repeat(64)},
                "note":format!("generation:t1:{output_sha}")} ]});
        (task, status)
    }
    fn workbench_fixture(task:&Value,status:&Value) -> super::super::Workbench {
        let mut w=super::super::Workbench::default();w.project="p".into();w.loaded_project="p".into();
        w.status=status.clone();w.selected_version="v1".into();w.settings.model_root="model-root".into();
        w.tab="models".into();w.visible=true;w.models.seed_handoff_fixture("p","model-root",json!([task]));w
    }
    fn submit_status(w:&mut super::super::Workbench,scope:super::super::ModelCandidateHandoffScope,status:Value) {
        let (tx,rx)=std::sync::mpsc::channel();
        let done=super::super::Completed{response:json!({"ok":true,"result":status.clone()}),status:Some(status),project:"p".into(),..Default::default()};
        tx.send(Ok(done)).unwrap();w.pending=Some(rx);w.pending_model_candidate=Some(scope);w.busy_label="model_candidate_handoff".into();
        w.tick(&egui::Context::default());
    }
    #[test]
    fn handoff_requires_matching_unique_current_project_job_and_generated_candidate() {
        let (task, status) = fixture();
        assert_eq!(target(&task, "p", &status), Some(("j1".into(), "c1".into())));
        assert!(target(&task, "other", &status).is_none());
        for (path, replacement) in [("/project_id",json!("other")),("/base_version",json!("v2")),
            ("/stale",json!(true)),("/status",json!("running")),("/job_id",json!("j2")),
            ("/candidate_id",json!("c2")),("/input_sha256",json!("e".repeat(64))),
            ("/output_sha256",json!("f".repeat(64)))] {
            let mut changed=task.clone(); *changed.pointer_mut(path).unwrap()=replacement;
            assert!(target(&changed,"p",&status).is_none(),"{path}");
        }
        for path in ["/versions", "/jobs", "/candidates"] {
            let mut duplicate=status.clone(); let values=duplicate.pointer_mut(path).unwrap().as_array_mut().unwrap();
            values.push(values[0].clone());
            assert!(target(&task,"p",&duplicate).is_none(),"duplicate {path}");
        }
        let mut changed=status.clone(); changed["current_version"]=json!("v2");
        assert!(target(&task,"p",&changed).is_none());
        let mut changed=status.clone(); changed["candidates"][0]["note"]=json!("unrelated");
        assert!(target(&task,"p",&changed).is_none());
    }
    #[test]
    fn workbench_handoff_only_navigates_and_drops_previous_patch_state() {
        let (task, status)=fixture();
        let mut w=workbench_fixture(&task,&status);
        w.selected_job="old-job".into();w.selected_candidate="old-candidate".into();
        w.mask_path="old-mask.png".into();w.candidate_path="old-image.png".into();
        w.candidate_crop_offset=[42,-8];w.candidate_crop_preview_sha="old".into();
        w.patch_rect=[1,2,3,4];w.feather=42.0;w.opacity=0.3;
        w.last_response=json!({"result":{"crop_plan":"old"}});
        let scope=w.model_candidate_scope("t1").unwrap();submit_status(&mut w,scope,status.clone());
        assert!(!w.error);assert_eq!(w.tab,"patch");assert_eq!(w.patch_view,"patch");
        assert_eq!(w.selected_job,"j1");assert_eq!(w.selected_candidate,"c1");
        assert!(w.mask_path.is_empty() && w.model_handoff_mask_pending);
        assert!(w.candidate_path.is_empty() && w.candidate_crop_preview_sha.is_empty());
        assert_eq!(w.candidate_crop_offset,[0,0]);assert_eq!(w.patch_rect,[0,0,0,0]);
        assert_eq!(w.feather,6.0);assert_eq!(w.opacity,1.0);assert!(w.last_response.is_null());
        assert!(w.pending.is_none() && w.actions.is_empty());assert_eq!(w.status,status);
        assert_eq!(w.current(),"v1");
    }
    #[test]
    fn workbench_rejects_changed_selection_and_duplicate_model_tasks_without_navigation() {
        let (task, status)=fixture();
        for case in ["selected","loaded","root","duplicate","busy"] {
            let mut w=workbench_fixture(&task,&status);
            let scope=w.model_candidate_scope("t1").unwrap();
            let tasks=if case=="duplicate" {json!([task,task])} else {json!([task])};
            w.models.seed_handoff_fixture("p","model-root",tasks);
            match case {"selected"=>w.selected_version="other".into(),"loaded"=>w.loaded_project="other".into(),
                "root"=>w.settings.model_root="other".into(),"busy"=>w.host_busy=true,_=>{}}
            w.mask_path="prior-mask".into();submit_status(&mut w,scope,status.clone());
            assert!(w.error,"{case}");assert_eq!(w.tab,"models","{case}");
            assert_eq!(w.mask_path,"prior-mask","{case}");assert!(w.pending.is_none() && w.actions.is_empty(),"{case}");
        }
    }
    #[test]
    fn async_response_rejects_external_base_source_task_or_asset_change() {
        let (task,status)=fixture();
        for case in ["external-base","source-sha","base-sha","job","candidate","task","tab","response-only"] {
            let mut w=workbench_fixture(&task,&status);let scope=w.model_candidate_scope("t1").unwrap();
            let mut latest=status.clone();
            match case {
                "external-base"=>latest["current_version"]=json!("v2"),
                "source-sha"=>latest["source"]["sha256"]=json!("f".repeat(64)),
                "base-sha"=>latest["versions"][0]["image"]["sha256"]=json!("f".repeat(64)),
                "job"=>latest["jobs"][0]["base_sha256"]=json!("f".repeat(64)),
                "candidate"=>latest["candidates"][0]["image"]["sha256"]=json!("f".repeat(64)),
                "task"=>{let mut t=task.clone();t["output_sha256"]=json!("f".repeat(64));w.models.seed_handoff_fixture("p","model-root",json!([t]));},
                "tab"=>w.tab="quality".into(),_=>{}
            }
            w.mask_path="prior-mask".into();
            if case=="response-only" {
                let(tx,rx)=std::sync::mpsc::channel();let mut changed=status.clone();changed["current_version"]=json!("v2");
                let done=super::super::Completed{response:json!({"ok":true,"result":changed}),status:Some(status.clone()),project:"p".into(),..Default::default()};
                tx.send(Ok(done)).unwrap();w.pending=Some(rx);w.pending_model_candidate=Some(scope);w.tick(&egui::Context::default());
            } else {submit_status(&mut w,scope,latest);}
            assert!(w.error,"{case}");assert_ne!(w.tab,"patch","{case}");assert_eq!(w.mask_path,"prior-mask","{case}");
            assert!(w.pending.is_none() && w.actions.is_empty(),"{case}");assert_eq!(w.status,status,"{case}");
        }
    }
    #[test]
    fn observed_source_change_cannot_be_undone_while_check_is_pending() {
        let (task,status)=fixture();let mut w=workbench_fixture(&task,&status);
        let scope=w.model_candidate_scope("t1").unwrap();let(tx,rx)=std::sync::mpsc::channel();
        w.pending=Some(rx);w.pending_model_candidate=Some(scope);w.status["source"]["sha256"]=json!("f".repeat(64));
        w.tick(&egui::Context::default());assert!(!w.pending_model_candidate.as_ref().unwrap().valid);
        w.status=status.clone();let done=super::super::Completed{response:json!({"ok":true,"result":status.clone()}),status:Some(status),project:"p".into(),..Default::default()};
        tx.send(Ok(done)).unwrap();w.tick(&egui::Context::default());
        assert!(w.error);assert_eq!(w.tab,"models");assert!(w.actions.is_empty());
    }
    #[test]
    fn same_tick_model_poll_with_new_master_invalidates_older_handoff_status() {
        let(task,status)=fixture();let mut w=workbench_fixture(&task,&status);let scope=w.model_candidate_scope("t1").unwrap();
        let mut newest=status.clone();newest["current_version"]=json!("v2");
        w.models.seed_pending_status_fixture("p","model-root",newest.clone());
        submit_status(&mut w,scope,status.clone());
        assert!(w.error);assert_eq!(w.tab,"models");assert_eq!(w.status,status);assert!(w.actions.is_empty());
        assert_eq!(w.models.pending_project_refresh().unwrap().1["current_version"],"v2");
    }
    #[test]
    fn handoff_requires_explicit_mask_but_manual_selection_keeps_existing_default() {
        let ctx=egui::Context::default();let (task,mut status)=fixture();
        status["jobs"][0]["mask_path"]=json!("current-task-mask.png");
        let mut w=workbench_fixture(&task,&status);
        let scope=w.model_candidate_scope("t1").unwrap();submit_status(&mut w,scope,status.clone());
        let frame=|w:&mut super::super::Workbench,events:Vec<egui::Event>| {
            let input=egui::RawInput{screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(1500.,1800.))),events,..Default::default()};
            let mut output=ctx.run_ui(input,|ui|w.patch_legacy_ui(ui,&ctx));output.textures_delta.clear();
        };
        frame(&mut w,vec![]);
        assert!(w.mask_path.is_empty());assert_eq!(w.patch_controls["handoff_composite_enabled"],false);
        let rect=w.patch_controls["handoff_default_mask_rect"].as_array().unwrap();
        let pos=egui::pos2(((rect[0].as_f64().unwrap()+rect[2].as_f64().unwrap())/2.) as f32,
            ((rect[1].as_f64().unwrap()+rect[3].as_f64().unwrap())/2.) as f32);
        let button=|pressed|egui::Event::PointerButton{pos,button:egui::PointerButton::Primary,pressed,modifiers:egui::Modifiers::NONE};
        frame(&mut w,vec![egui::Event::PointerMoved(pos),button(true)]);frame(&mut w,vec![button(false)]);
        assert_eq!(w.mask_path,"current-task-mask.png");assert_eq!(w.patch_controls["handoff_composite_enabled"],true);
        assert!(w.pending.is_none() && w.actions.is_empty());
        w.model_handoff_mask_pending=false;w.mask_path.clear();frame(&mut w,vec![]);
        assert_eq!(w.mask_path,"current-task-mask.png");
    }

    // Render an actual scroll area over several egui frames. The leading space
    // models a tall portrait preview; no photograph or system mouse is needed.
    fn scroll_frame(w:&mut super::super::Workbench, ctx:&egui::Context, height:f32,
                    time:f64, events:Vec<egui::Event>) -> (f32,egui::Rect) {
        let mut answer=None;
        let input=egui::RawInput {screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(1000.,height))),
            time:Some(time),events,..Default::default()};
        let mut output=ctx.run_ui(input,|ui|{
            let result=egui::ScrollArea::vertical().id_salt("handoff-mask-scroll-test").show(ui,|ui|{
                ui.add_space(700.);
                w.patch_legacy_ui(ui,ctx);
            });
            answer=Some((result.state.offset.y,result.inner_rect));
        });
        output.textures_delta.clear();
        answer.unwrap()
    }

    #[test]
    fn model_mask_scroll_is_once_user_can_scroll_and_next_handoff_can_scroll_again() {
        for height in [600.,240.] {
            let ctx=egui::Context::default(); let(task,status)=fixture();
            let mut w=workbench_fixture(&task,&status);
            let scope=w.model_candidate_scope("t1").unwrap();submit_status(&mut w,scope,status.clone());
            assert!(w.model_mask_scroll.is_some());
            // egui applies a zero-duration target on the subsequent frame.
            let _=scroll_frame(&mut w,&ctx,height,0.0,vec![]);
            let(first,_)=scroll_frame(&mut w,&ctx,height,0.1,vec![]);
            assert!(first>0.,"auto scroll did not move for height={height}, offset={first}");
            assert!(w.model_mask_scroll.is_none());assert!(w.mask_path.is_empty());
            assert_eq!(w.patch_controls["handoff_composite_enabled"],false);
            let(_,viewport)=scroll_frame(&mut w,&ctx,height,0.15,vec![]);
            let rect=w.patch_controls["handoff_default_mask_rect"].as_array().unwrap();
            let y=(rect[1].as_f64().unwrap()+rect[3].as_f64().unwrap()) as f32/2.;
            assert!(viewport.y_range().contains(y),"mask button not visible for height={height}: {viewport:?}, y={y}");
            let pointer=viewport.center();
            let(mut offset,_)=scroll_frame(&mut w,&ctx,height,0.2,vec![egui::Event::PointerMoved(pointer),egui::Event::MouseWheel{
                unit:egui::MouseWheelUnit::Point,delta:egui::vec2(0.,500.),phase:egui::TouchPhase::Move,modifiers:egui::Modifiers::NONE}]);
            for i in 1..10 {let(value,_)=scroll_frame(&mut w,&ctx,height,0.2+i as f64*0.1,vec![]);offset=value;}
            assert!(offset<first,"manual upward scrolling was overridden: first={first}, after={offset}");
            assert!(w.model_mask_scroll.is_none());assert!(w.mask_path.is_empty());assert!(w.actions.is_empty());
            w.tab="models".into();let scope=w.model_candidate_scope("t1").unwrap();submit_status(&mut w,scope,status.clone());
            let _=scroll_frame(&mut w,&ctx,height,2.0,vec![]);
            let(again,_)=scroll_frame(&mut w,&ctx,height,2.1,vec![]);
            assert!(again>offset,"second handoff did not re-position");
            assert!(w.model_mask_scroll.is_none());assert!(w.mask_path.is_empty());
        }
    }

    #[test]
    fn model_mask_scroll_is_discarded_when_context_changes() {
        let(task,status)=fixture();
        for case in ["tab","project","base","job","candidate","task","hidden","mask"] {
            let mut w=workbench_fixture(&task,&status);let scope=w.model_candidate_scope("t1").unwrap();
            submit_status(&mut w,scope,status.clone());assert!(w.model_mask_scroll.is_some());
            match case {
                "tab"=>w.tab="quality".into(),"project"=>w.project="different".into(),
                "base"=>w.status["current_version"]=json!("v2"),"job"=>w.selected_job="other".into(),
                "candidate"=>w.selected_candidate="other".into(),"task"=>w.models.seed_handoff_fixture("p","model-root",json!([])),
                "hidden"=>w.visible=false,"mask"=>w.mask_path="user-selected.png".into(),_=>{}
            }
            w.reconcile_model_mask_scroll();assert!(w.model_mask_scroll.is_none(),"{case}");
            // Restoring an old context cannot resurrect the one-shot request.
            w.project="p".into();w.status=status.clone();w.tab="patch".into();w.visible=true;
            w.selected_job="j1".into();w.selected_candidate="c1".into();w.mask_path.clear();
            w.models.seed_handoff_fixture("p","model-root",json!([task]));
            w.reconcile_model_mask_scroll();assert!(w.model_mask_scroll.is_none(),"{case}");
            assert!(w.pending.is_none() && w.actions.is_empty(),"{case}");
        }
    }
}

//! Local native-pixel raster amendments; the saved parent remains authoritative.
use super::{mask_inspect::RefineSnapshot, s};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use egui::{Color32, Pos2, Rect, Sense, TextureHandle, pos2, vec2};
use image::{ImageEncoder, codecs::png::PngEncoder};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

const MAX_PIXELS: u64 = 8_000_000;
const MAX_EXPERIMENTAL_PIXELS: u64 = 64_000_000;
const MAX_OPS: usize = 32;
const MAX_AREA: u64 = 8_000_000;
const MAX_B64: usize = 1024 * 1024;
const MAX_STROKE_POINTS: usize = 1024;
const MAX_STROKE_STEPS: u64 = 2048;
const JOURNAL: &str = ".natural-shaping-mask-refine-pending.json";

fn requires_pinned_core(request: &Value) -> bool {
    s(request,"op") == "quality_mask_refine_guarded" || request["allow_protection_erase"] == true
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum Tool {
    TargetAdd,
    TargetErase,
    ProtectAdd,
    ProtectErase,
}
impl Tool {
    fn fields(self) -> (&'static str, &'static str) {
        match self {
            Self::TargetAdd => ("target", "add"),
            Self::TargetErase => ("target", "erase"),
            Self::ProtectAdd => ("protection", "add"),
            Self::ProtectErase => ("protection", "erase"),
        }
    }
    fn color(self) -> Color32 {
        match self {
            Self::TargetAdd => Color32::from_rgba_unmultiplied(35, 170, 255, 160),
            Self::TargetErase => Color32::from_rgba_unmultiplied(255, 40, 100, 160),
            Self::ProtectAdd => Color32::from_rgba_unmultiplied(255, 150, 30, 180),
            Self::ProtectErase => Color32::from_rgba_unmultiplied(180, 85, 235, 180),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    fn root() -> PathBuf {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let id = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path =
            std::env::temp_dir().join(format!("ns-mask-refine-test-{}-{id}-{}", std::process::id(), NEXT.fetch_add(1,std::sync::atomic::Ordering::Relaxed)));
        fs::create_dir(&path).unwrap();
        path
    }
    fn binding(path: &Path, size: [u32; 2]) -> Value {
        json!({"project":path.to_string_lossy(),"source_version":"v1","source_sha256":"a".repeat(64),"native_size":size,
            "job_id":"j1","mask_id":"m1","mask_sha256":"b".repeat(64),"protection_sha256":"c".repeat(64),"plan_id":"p1","treatment_id":null})
    }
    fn snap() -> Value {
        json!({"rect":[0,0,16,16],"snapshot":"saved_target_and_protection_only"})
    }
    fn load(panel: &mut Refinement, ctx: &egui::Context, b: &Value, r: &Value, authority: &Value) {
        panel.sync(
            Some((
                b,
                r,
                &vec![255; 16 * 16 * 4],
                &vec![128; 16 * 16],
                &vec![1; 16 * 16],
            )),
            Some(authority),
            s(b,"project"),
            ctx,
        );
    }
    fn stroke(tool: Tool) -> Stroke {
        Stroke {
            tool,
            points: vec![[4, 4], [8, 4]],
            radius: 1,
            strength: 128,
        }
    }
    #[test]
    fn user_protection_erase_requires_explicit_opt_in_and_separate_target_add() {
        let path=root();let ctx=egui::Context::default();let mut panel=Refinement::default();
        load(&mut panel,&ctx,&binding(&path,[16,16]),&snap(),&json!({"authority_hash":"h"}));
        panel.save_draft_change(vec![stroke(Tool::ProtectErase)]);
        assert!(panel.can_edit(), "message={} error={} scope={} images={} strokes={} stranded={}", panel.message, panel.draft_error, panel.scope.is_some(), panel.images.len(), panel.strokes.len(), panel.stranded.len());
        let request=panel.make_request().unwrap();
        assert_eq!(request["allow_protection_erase"],json!(true));
        assert_eq!(request["operations"][0]["channel"],json!("protection"));
        assert_eq!(request["operations"][0]["action"],json!("erase"));
        panel.save_draft_change(vec![stroke(Tool::ProtectErase),stroke(Tool::TargetAdd)]);
        assert!(panel.make_request().is_err());
        panel.save_draft_change(vec![stroke(Tool::ProtectAdd)]);
        assert!(panel.make_request().unwrap().get("allow_protection_erase").is_none());
        fs::remove_dir_all(path).unwrap();
    }
    #[cfg(target_os = "windows")]
    fn test_core_identity() -> super::super::GuardedCoreIdentity {
        super::super::GuardedCoreIdentity { configured:"test-core".into(), canonical:PathBuf::from("test-core"), arguments:vec!["request".into()], sha256:"a".repeat(64) }
    }
    #[test]
    fn large_experiment_is_explicit_capability_bound_and_size_limited() {
        let path = root();
        let ctx = egui::Context::default();
        let r = snap(); let auth = json!({"authority_hash":"h"});
        let mut p = Refinement::default();
        load(&mut p, &ctx, &binding(&path, [8_000_000, 1]), &r, &auth);
        assert_eq!(p.request_operation().unwrap(), "quality_mask_refine");
        load(&mut p, &ctx, &binding(&path, [8_000_001, 1]), &r, &auth);
        assert!(!p.can_edit());
        p.set_large_guard_available(true);
        assert!(!p.can_edit(), "experiment must be explicitly enabled");
        p.experimental_large = true;
        assert_eq!(p.can_edit(), cfg!(target_os = "windows"));
        if cfg!(target_os = "windows") { assert_eq!(p.request_operation().unwrap(), "quality_mask_refine_guarded"); }
        p.set_large_guard_available(false);
        assert!(!p.can_edit() && !p.experimental_large);
        load(&mut p, &ctx, &binding(&path, [8_000, 8_000]), &r, &auth);
        p.set_large_guard_available(true); p.experimental_large = true;
        assert_eq!(p.can_edit(), cfg!(target_os = "windows"));
        load(&mut p, &ctx, &binding(&path, [64_000_001, 1]), &r, &auth);
        p.set_large_guard_available(true); p.experimental_large = true;
        assert!(!p.can_edit());
        fs::remove_dir_all(path).unwrap();
    }
    #[test]
    fn unavailable_large_capability_does_not_cancel_small_stroke() {
        let mut p=Refinement {active:Some(stroke(Tool::TargetErase)),active_origin:Some((pos2(1.0,1.0),1.0)),..Default::default()};
        p.set_large_guard_available(false);
        assert!(p.active.is_some() && p.active_origin.is_some());
        p.experimental_large=true;
        p.set_large_guard_available(false);
        assert!(p.active.is_none() && p.active_origin.is_none());
    }
    #[test]
    fn crop_change_blocks_active_unsaved_and_pending_work_but_keeps_durable_draft() {
        let path=root();let project=path.to_str().unwrap();let ctx=egui::Context::default();
        let mut p=Refinement::default();load(&mut p,&ctx,&binding(&path,[16,16]),&snap(),&json!({"authority_hash":"h"}));
        assert!(p.can_change_crop(project));
        p.active=Some(stroke(Tool::TargetErase));assert!(!p.can_change_crop(project) && !p.can_read_crop());p.active=None;
        p.draft_error=true;assert!(!p.can_change_crop(project) && !p.can_read_crop());p.draft_error=false;
        p.inflight=true;assert!(!p.can_change_crop(project));p.inflight=false;
        p.save_draft_change(vec![stroke(Tool::TargetErase)]);assert!(p.can_change_crop(project));
        let file=path.join(JOURNAL);fs::write(&file,b"existing pending record").unwrap();
        assert!(!p.can_change_crop(project));assert!(p.can_read_crop());assert_eq!(fs::read(&file).unwrap(),b"existing pending record");
        fs::remove_file(&file).unwrap();p.journal=Some(json!({}));assert!(!p.can_change_crop(project));
        p.journal=None;p.verify_pending=Some((json!({}),json!({})));assert!(!p.can_change_crop(project) && !p.can_read_crop());
        assert!(!p.can_change_crop(""));fs::remove_dir_all(path).unwrap();
    }
    #[test]
    fn pending_recovery_crop_requires_intact_matching_scope_and_survives_restart() {
        let path=root();let b=binding(&path,[16,16]);let r=snap();let authority=json!({"authority_hash":"h"});let ctx=egui::Context::default();
        let mut p=Refinement::default();load(&mut p,&ctx,&b,&r,&authority);p.save_draft_change(vec![stroke(Tool::TargetErase)]);
        let request=p.submit().unwrap();let file=path.join(JOURNAL);let original=fs::read(&file).unwrap();
        let mut reopened=Refinement::default();let project=path.to_str().unwrap();
        assert!(!reopened.can_change_crop(project));assert!(reopened.can_read_crop());
        assert_eq!(reopened.pending_recovery_crop(project,Some(&b),Some(&authority)),Some([0,0,16,16]));
        let mut other=b.clone();other["mask_id"]=json!("other");
        assert!(reopened.pending_recovery_crop(project,Some(&other),Some(&authority)).is_none());
        assert!(reopened.pending_recovery_crop(project,Some(&b),Some(&json!({"authority_hash":"changed"}))).is_none());
        load(&mut reopened,&ctx,&b,&r,&authority);assert_eq!(reopened.submit().unwrap(),request);assert_eq!(fs::read(&file).unwrap(),original);
        reopened.inflight=false;
        let mut damaged:Value=serde_json::from_slice(&original).unwrap();damaged["scope"]["rect"]=json!([1,1,16,16]);
        fs::write(&file,serde_json::to_vec(&damaged).unwrap()).unwrap();let bytes=fs::read(&file).unwrap();
        assert!(reopened.pending_recovery_crop(project,Some(&b),Some(&authority)).is_none());assert_eq!(fs::read(&file).unwrap(),bytes);
        fs::remove_dir_all(path).unwrap();
    }
    #[cfg(target_os = "windows")]
    #[test]
    fn user_protection_erase_small_image_requires_confirmed_capability_and_stable_core() {
        let path=root(); let exe=path.join("natural-shaping-core.exe"); fs::write(&exe,b"before").unwrap();
        let settings=super::super::Settings {core_executable:exe.to_string_lossy().into_owned(),..Default::default()};
        let b=binding(&path,[16,16]); let ctx=egui::Context::default();
        let mut panel=Refinement::default(); load(&mut panel,&ctx,&b,&snap(),&json!({"authority_hash":"h"}));
        panel.save_draft_change(vec![stroke(Tool::ProtectErase)]);
        let mut identity=Some(super::super::guarded_core_identity(&settings).unwrap());
        assert!(!panel.preflight_large_guard(&settings,&mut identity), "missing capability must fail closed");
        assert!(!journal_path(s(&b,"project")).unwrap().exists());
        panel.snapshot["_ui_user_protection_erase_supported"]=json!(true);
        assert!(panel.preflight_large_guard(&settings,&mut identity));
        fs::write(&exe,b"changed").unwrap();
        assert!(!panel.preflight_large_guard(&settings,&mut identity));
        assert!(identity.is_none()); assert_eq!(panel.strokes.len(),1);
        assert!(!journal_path(s(&b,"project")).unwrap().exists());
        fs::remove_dir_all(path).unwrap();
    }
    #[cfg(target_os = "windows")]
    #[test]
    fn user_protection_erase_small_image_journal_pins_core_and_recovers_exact_request() {
        let path=root(); let b=binding(&path,[16,16]); let r=snap();
        let auth=json!({"authority_hash":"h"}); let ctx=egui::Context::default();
        let mut panel=Refinement::default(); load(&mut panel,&ctx,&b,&r,&auth);
        panel.save_draft_change(vec![stroke(Tool::ProtectErase)]);
        assert!(panel.submit().is_err(), "a core identity is required even for small images");
        assert!(!journal_path(s(&b,"project")).unwrap().exists());
        panel.verified_guarded_core=Some(test_core_identity());
        let request=panel.submit().unwrap(); assert_eq!(request["allow_protection_erase"],true);
        let journal=fs::read(journal_path(s(&b,"project")).unwrap()).unwrap();
        let parsed:Value=serde_json::from_slice(&journal).unwrap(); assert_eq!(parsed["schema"],3);
        panel.failed("synthetic: response lost");
        let mut reopened=Refinement::default();
        assert_eq!(reopened.pending_recovery_crop(s(&b,"project"),Some(&b),Some(&auth)),Some([0,0,16,16]));
        load(&mut reopened,&ctx,&b,&r,&auth);
        let mut other=test_core_identity(); other.sha256="b".repeat(64);
        reopened.verified_guarded_core=Some(other);
        assert!(reopened.submit().is_err());
        assert_eq!(fs::read(journal_path(s(&b,"project")).unwrap()).unwrap(),journal);
        reopened.verified_guarded_core=Some(test_core_identity());
        assert_eq!(reopened.submit().unwrap(),request);
        fs::remove_dir_all(path).unwrap();
    }
    #[cfg(target_os = "windows")]
    #[test]
    fn changed_core_is_rejected_before_creating_journal_and_preserves_draft() {
        let path=root();let exe=path.join("natural-shaping-core.exe");fs::write(&exe,b"before").unwrap();
        let settings=super::super::Settings {core_executable:exe.to_string_lossy().into_owned(),..Default::default()};
        let mut identity=Some(super::super::guarded_core_identity(&settings).unwrap());
        let mut p=Refinement::default();let b=binding(&path,[3000,3000]);
        load(&mut p,&egui::Context::default(),&b,&snap(),&json!({"authority_hash":"h"}));
        p.set_large_guard_available(true);p.experimental_large=true;p.save_draft_change(vec![stroke(Tool::TargetErase)]);
        fs::write(&exe,b"changed").unwrap();
        assert!(!p.preflight_large_guard(&settings,&mut identity));
        assert!(identity.is_none() && !p.large_guard_available && p.strokes.len()==1);
        assert!(!journal_path(s(&b,"project")).unwrap().exists());
        fs::remove_dir_all(path).unwrap();
    }
    #[cfg(target_os = "windows")]
    #[test]
    fn guarded_journal_retries_verbatim_and_legacy_large_journal_fails_closed() {
        let path=root(); let b=binding(&path,[3000,3000]); let r=snap();
        let auth=json!({"authority_hash":"h"}); let ctx=egui::Context::default();
        let mut p=Refinement::default(); load(&mut p,&ctx,&b,&r,&auth);
        p.set_large_guard_available(true); p.experimental_large=true;
        p.verified_guarded_core=Some(test_core_identity());
        p.save_draft_change(vec![stroke(Tool::TargetErase)]);
        let request=p.submit().unwrap(); assert_eq!(request["op"],"quality_mask_refine_guarded");
        p.failed("resource_insufficient: retry later");
        let file=journal_path(s(&b,"project")).unwrap(); let persisted=fs::read(&file).unwrap();
        let fresh=Refinement::default();
        assert_eq!(fresh.pending_recovery_crop(s(&b,"project"),Some(&b),Some(&auth)),Some([0,0,16,16]));
        p.set_large_guard_available(false); assert!(p.submit().is_err()); assert_eq!(fs::read(&file).unwrap(),persisted);
        let mut reopened=Refinement::default();load(&mut reopened,&ctx,&b,&r,&auth);
        reopened.set_large_guard_available(true); assert!(reopened.submit().is_err());
        reopened.experimental_large=true;let mut changed=test_core_identity();changed.sha256="b".repeat(64);
        reopened.verified_guarded_core=Some(changed);assert!(reopened.submit().is_err());assert_eq!(fs::read(&file).unwrap(),persisted);
        reopened.verified_guarded_core=Some(test_core_identity());assert_eq!(reopened.submit().unwrap(),request);
        assert_eq!(fs::read(&file).unwrap(),persisted);
        for field in ["request","core","revision","digest"] {
            let mut damaged:Value=serde_json::from_slice(&persisted).unwrap();
            match field {
                "request"=>damaged["request"]["request_id"]=json!("ui-tampered"),
                "core"=>damaged["core"]["sha256"]=json!("d".repeat(64)),
                "revision"=>damaged["draft_revision"]=json!(999),
                _=>damaged["sha256"]=json!("e".repeat(64)),
            }
            let bytes=serde_json::to_vec(&damaged).unwrap();fs::write(&file,&bytes).unwrap();
            let mut retry=Refinement::default();load(&mut retry,&ctx,&b,&r,&auth);
            retry.set_large_guard_available(true);retry.experimental_large=true;retry.verified_guarded_core=Some(test_core_identity());
            assert!(retry.submit().is_err(),"tampered {field}");assert_eq!(fs::read(&file).unwrap(),bytes);
        }
        fs::write(&file,&persisted).unwrap();
        // An older guarded journal with no executable identity remains untouched.
        let scope=reopened.scope.clone().unwrap();let revision=json!(reopened.draft_revision);
        let hash=journal_digest(&scope,&request,&revision).unwrap();
        let old_guarded=json!({"schema":2,"scope":scope,"request":request,"draft_revision":revision,"sha256":hash});
        fs::remove_file(&file).unwrap();persist_journal(&file,&old_guarded).unwrap();
        reopened.journal=Some(old_guarded);reopened.inflight=false;let old=fs::read(&file).unwrap();
        assert!(reopened.submit().is_err());assert_eq!(fs::read(&file).unwrap(),old);
        // Create a separate legacy unguarded journal tied to a large scope.
        let scope=reopened.scope.clone().unwrap(); let mut legacy=request.clone(); legacy["op"]=json!("quality_mask_refine");
        let revision=json!(reopened.draft_revision); let hash=journal_digest(&scope,&legacy,&revision).unwrap();
        let record=json!({"schema":2,"scope":scope,"request":legacy,"draft_revision":revision,"sha256":hash});
        fs::remove_file(&file).unwrap(); persist_journal(&file,&record).unwrap();
        reopened.journal=Some(record.clone()); reopened.inflight=false;
        let old=fs::read(&file).unwrap(); assert!(reopened.submit().is_err());
        assert_eq!(fs::read(&file).unwrap(),old); assert_eq!(read_journal(&file).unwrap(),Some(record));
        fs::remove_dir_all(path).unwrap();
    }
    #[test]
    fn saved_coverage_png_keeps_native_coordinates_soft_strength_and_stroke_order() {
        let first = stroke_operation(&stroke(Tool::TargetErase), [100, 200, 16, 16]).unwrap();
        let second = stroke_operation(&stroke(Tool::ProtectAdd), [100, 200, 16, 16]).unwrap();
        assert_eq!(first["channel"], "target");
        assert_eq!(first["action"], "erase");
        assert_eq!(second["channel"], "protection");
        assert_eq!(second["action"], "add");
        assert_eq!(first["rect"], json!([103, 203, 7, 3]));
        let raw = STANDARD.decode(s(&first, "coverage_png_base64")).unwrap();
        let image = image::load(Cursor::new(raw), image::ImageFormat::Png)
            .unwrap()
            .to_luma8();
        assert_eq!(image.get_pixel(1, 1).0[0], 128);
        assert_eq!(image.get_pixel(3, 1).0[0], 128);
        assert_eq!(image.get_pixel(0, 0).0[0], 0);
    }
    #[test]
    fn durable_retry_keeps_same_request_and_rejects_scope_changes() {
        let path = root();
        let b = binding(&path, [16, 16]);
        let r = snap();
        let auth = json!({"authority_hash":"h1"});
        let ctx = egui::Context::default();
        let mut first = Refinement::default();
        load(&mut first, &ctx, &b, &r, &auth);
        first.save_draft_change(vec![stroke(Tool::TargetErase), stroke(Tool::ProtectAdd)]);
        let request = first.submit().unwrap();
        assert!(path.join(JOURNAL).is_file());
        first.failed("interrupted");
        assert_eq!(first.submit().unwrap(), request);
        let mut reopened = Refinement::default();
        load(&mut reopened, &ctx, &b, &r, &auth);
        assert!(reopened.journal.is_some());
        assert_eq!(reopened.submit().unwrap(), request);
        let changed = json!({"authority_hash":"h2"});
        reopened.guard(
            Some((
                &b,
                &r,
                &vec![0; 16 * 16 * 4],
                &vec![0; 16 * 16],
                &vec![0; 16 * 16],
            )),
            Some(&changed),
        );
        assert!(reopened.submit().is_err());
        assert!(path.join(JOURNAL).is_file());
        fs::remove_dir_all(path).unwrap();
    }
    #[test]
    fn unsaved_strokes_survive_scope_changes_and_process_restart_until_explicit_discard() {
        let path=root();let b=binding(&path,[16,16]);let r=snap();let auth=json!({"authority_hash":"h1"});let ctx=egui::Context::default();
        let mut p=Refinement::default();load(&mut p,&ctx,&b,&r,&auth);
        p.save_draft_change(vec![stroke(Tool::TargetErase)]);assert!(!p.draft_error);
        p.guard(None,None);assert!(p.strokes.is_empty());
        load(&mut p,&ctx,&b,&r,&auth);assert_eq!(p.strokes.len(),1);
        let changed=json!({"authority_hash":"h2"});
        p.guard(Some((&b,&r,&vec![0;1024],&vec![0;256],&vec![0;256])),Some(&changed));
        load(&mut p,&ctx,&b,&r,&changed);assert!(p.strokes.is_empty());
        let history=draft_history(s(&b,"project")).unwrap();assert_eq!(history.len(),1);assert_eq!(history[0]["mask_id"],"m1");assert_eq!(history[0]["stroke_count"],1);
        let mut reopened=Refinement::default();load(&mut reopened,&ctx,&b,&r,&auth);assert_eq!(reopened.strokes.len(),1);
        reopened.save_draft_change(vec![]);assert!(!reopened.draft_error);
        let mut after_discard=Refinement::default();load(&mut after_discard,&ctx,&b,&r,&auth);assert!(after_discard.strokes.is_empty());
        fs::remove_dir_all(path).unwrap();
    }
    #[test]
    fn failed_draft_write_keeps_memory_and_can_be_retried_after_scope_changes() {
        let path=root();let b=binding(&path,[16,16]);let r=snap();let auth=json!({"authority_hash":"h"});let ctx=egui::Context::default();
        let mut p=Refinement::default();load(&mut p,&ctx,&b,&r,&auth);
        fs::write(path.join(DRAFT_DIR),b"not a directory").unwrap();
        p.save_draft_change(vec![stroke(Tool::TargetErase)]);assert!(p.draft_error);assert_eq!(p.strokes.len(),1);assert!(p.submit().is_err());
        // Same UI frame: crop invalidation reaches sync directly, before guard.
        p.sync(None,None,s(&b,"project"),&ctx);assert_eq!(p.stranded.len(),1);
        fs::remove_file(path.join(DRAFT_DIR)).unwrap();
        let (scope,strokes,revision)=p.stranded.remove(0);write_draft(&scope,revision,&strokes).unwrap();
        let mut reopened=Refinement::default();load(&mut reopened,&ctx,&b,&r,&auth);assert_eq!(reopened.strokes.len(),1);
        fs::remove_dir_all(path).unwrap();
    }
    #[test]
    fn draft_append_conflict_and_corruption_fail_closed() {
        let path=root();let b=binding(&path,[16,16]);let r=snap();let auth=json!({"authority_hash":"h"});let ctx=egui::Context::default();
        let mut p=Refinement::default();load(&mut p,&ctx,&b,&r,&auth);let scope=p.scope.clone().unwrap();
        let one=vec![stroke(Tool::TargetErase)];let two=vec![stroke(Tool::ProtectAdd)];
        let (a,b)=std::thread::scope(|s|{let a=s.spawn(||write_draft(&scope,0,&one));let b=s.spawn(||write_draft(&scope,0,&two));(a.join().unwrap(),b.join().unwrap())});
        assert_ne!(a.is_ok(),b.is_ok());let (revision,saved)=read_draft(&scope).unwrap();assert_eq!(revision,1);assert_eq!(saved.len(),1);
        let (dir,key)=draft_location(&scope).unwrap();let record=dir.join(format!("draft-{key}-1.json"));fs::write(record,b"broken").unwrap();
        assert!(read_draft(&scope).is_err());fs::remove_dir_all(path).unwrap();
    }
    #[test]
    fn abandoned_partial_temp_does_not_block_restarting_draft() {
        let path=root();let b=binding(&path,[16,16]);let r=snap();let auth=json!({"authority_hash":"h"});let ctx=egui::Context::default();
        let mut p=Refinement::default();load(&mut p,&ctx,&b,&r,&auth);let scope=p.scope.clone().unwrap();
        let (dir,key)=draft_location(&scope).unwrap();ensure_draft_dir(&dir).unwrap();
        let id=format!("d-{}-1",&key[..32]);let old=dir.join(format!("{JOURNAL}.{id}.123-456-0.tmp"));fs::write(&old,b"partial").unwrap();
        write_draft(&scope,0,&[stroke(Tool::TargetErase)]).unwrap();assert!(old.exists());
        assert_eq!(read_draft(&scope).unwrap().1.len(),1);fs::remove_dir_all(path).unwrap();
    }
    #[test]
    fn conflicting_in_memory_draft_is_safely_backed_up_and_visible() {
        let path=root();let b=binding(&path,[16,16]);let r=snap();let auth=json!({"authority_hash":"h"});let ctx=egui::Context::default();
        let mut a=Refinement::default();let mut other=Refinement::default();load(&mut a,&ctx,&b,&r,&auth);load(&mut other,&ctx,&b,&r,&auth);
        a.save_draft_change(vec![stroke(Tool::TargetErase)]);other.save_draft_change(vec![stroke(Tool::ProtectAdd)]);
        assert!(other.draft_error);assert_eq!(other.strokes.len(),1);
        other.sync(None,None,s(&b,"project"),&ctx);assert_eq!(other.stranded.len(),1);
        let (scope,strokes,_)=other.stranded.remove(0);let id=backup_strokes(&scope,&strokes).unwrap();
        let (restored,backup)=read_backup(s(&b,"project"),&id).unwrap();assert_eq!(restored,scope);assert_eq!(backup.len(),1);
        let history=draft_history(s(&b,"project")).unwrap();assert_eq!(history.len(),2);assert!(history.iter().any(|x|s(x,"backup_id")==id));
        let (_,saved)=read_draft(&scope).unwrap();assert!(saved[0].tool==Tool::TargetErase);
        fs::remove_dir_all(path).unwrap();
    }
    #[test]
    fn failed_empty_change_can_reload_concurrent_revision_without_writing() {
        let path=root();let b=binding(&path,[16,16]);let r=snap();let auth=json!({"authority_hash":"h"});let ctx=egui::Context::default();
        let mut a=Refinement::default();load(&mut a,&ctx,&b,&r,&auth);
        a.save_draft_change(vec![stroke(Tool::TargetErase)]);
        let mut other=Refinement::default();load(&mut other,&ctx,&b,&r,&auth);
        a.save_draft_change(vec![stroke(Tool::TargetErase),stroke(Tool::ProtectAdd)]);
        let scope=a.scope.clone().unwrap();let before=read_draft(&scope).unwrap();
        other.save_draft_change(vec![]);
        assert!(other.draft_error && other.empty_change_failed && other.strokes.is_empty());
        assert!(other.submit().is_err());
        other.abandon_empty_change().unwrap();
        let after=read_draft(&scope).unwrap();
        assert_eq!(before.0,after.0);assert_eq!(serde_json::to_value(&before.1).unwrap(),serde_json::to_value(&after.1).unwrap());
        assert_eq!(other.draft_revision,before.0);assert_eq!(other.strokes.len(),2);assert!(!other.draft_error);
        fs::remove_dir_all(path).unwrap();
    }
    #[test]
    fn failed_empty_change_stays_locked_when_current_revision_cannot_be_read() {
        let path=root();let b=binding(&path,[16,16]);let r=snap();let auth=json!({"authority_hash":"h"});let ctx=egui::Context::default();
        let mut a=Refinement::default();load(&mut a,&ctx,&b,&r,&auth);a.save_draft_change(vec![stroke(Tool::TargetErase)]);
        let mut other=Refinement::default();load(&mut other,&ctx,&b,&r,&auth);a.save_draft_change(vec![stroke(Tool::ProtectAdd)]);
        let scope=a.scope.clone().unwrap();other.save_draft_change(vec![]);
        let (dir,key)=draft_location(&scope).unwrap();fs::write(dir.join(format!("draft-{key}-2.json")),b"broken").unwrap();
        assert!(other.abandon_empty_change().is_err());assert!(other.draft_error && other.empty_change_failed);
        assert!(!other.can_edit());assert!(other.submit().is_err());
        fs::remove_dir_all(path).unwrap();
    }
    #[test]
    fn failed_empty_change_survives_crop_or_reset_until_explicit_abandonment() {
        for reset in [false,true] {
            let path=root();let b=binding(&path,[16,16]);let r=snap();let auth=json!({"authority_hash":"h"});let ctx=egui::Context::default();
            let mut a=Refinement::default();load(&mut a,&ctx,&b,&r,&auth);a.save_draft_change(vec![stroke(Tool::TargetErase)]);
            let mut other=Refinement::default();load(&mut other,&ctx,&b,&r,&auth);
            a.save_draft_change(vec![stroke(Tool::ProtectAdd)]);let scope=a.scope.clone().unwrap();
            let before=read_draft(&scope).unwrap();other.save_draft_change(vec![]);
            if reset {other.guard(None,None);} else {other.sync(None,None,s(&b,"project"),&ctx);}
            assert_eq!(other.stranded.len(),1);assert!(other.stranded[0].1.is_empty());
            load(&mut other,&ctx,&b,&r,&auth);assert!(!other.can_edit());
            other.abandon_stranded_empty().unwrap();assert!(other.can_edit());
            let after=read_draft(&scope).unwrap();assert_eq!(before.0,after.0);
            assert_eq!(serde_json::to_value(&before.1).unwrap(),serde_json::to_value(&after.1).unwrap());
            assert!(other.strokes[0].tool==Tool::ProtectAdd);
            fs::remove_dir_all(path).unwrap();
        }
    }
    #[test]
    fn nonempty_conflict_cannot_be_abandoned_as_empty_and_can_be_backed_up() {
        let path=root();let b=binding(&path,[16,16]);let r=snap();let auth=json!({"authority_hash":"h"});let ctx=egui::Context::default();
        let mut a=Refinement::default();let mut other=Refinement::default();load(&mut a,&ctx,&b,&r,&auth);load(&mut other,&ctx,&b,&r,&auth);
        a.save_draft_change(vec![stroke(Tool::TargetErase)]);other.save_draft_change(vec![stroke(Tool::ProtectAdd)]);
        assert!(other.abandon_empty_change().is_err());other.guard(None,None);assert!(other.abandon_stranded_empty().is_err());
        let (scope,strokes,_)=&other.stranded[0];let id=backup_strokes(scope,strokes).unwrap();
        let (_,backup)=read_backup(s(&b,"project"),&id).unwrap();assert!(backup[0].tool==Tool::ProtectAdd);
        assert!(read_draft(scope).unwrap().1[0].tool==Tool::TargetErase);fs::remove_dir_all(path).unwrap();
    }
    #[test]
    fn oversize_and_incomplete_scope_cannot_submit() {
        let path = root();
        let ctx = egui::Context::default();
        let b = binding(&path, [8000001, 1]);
        let r = snap();
        let auth = json!({"authority_hash":"h"});
        let mut p = Refinement::default();
        load(&mut p, &ctx, &b, &r, &auth);
        p.strokes.push(stroke(Tool::TargetErase));
        assert!(!p.can_edit());
        assert!(p.submit().is_err());
        assert!(!path.join(JOURNAL).exists());
        let mut p = Refinement::default();
        p.sync(
            Some((&b, &r, &vec![0; 1024], &vec![0; 256], &vec![0; 256])),
            None,
            s(&b,"project"),
            &ctx,
        );
        assert!(!p.can_edit());
        fs::remove_dir_all(path).unwrap();
    }
    #[test]
    fn explicit_prepublication_unsafe_rejection_releases_only_matching_journal() {
        let path = root();
        let b = binding(&path, [16, 16]);
        let r = snap();
        let auth = json!({"authority_hash":"h"});
        let ctx = egui::Context::default();
        let mut p = Refinement::default();
        load(&mut p, &ctx, &b, &r, &auth);
        p.save_draft_change(vec![stroke(Tool::TargetAdd)]);
        p.submit().unwrap();
        p.failed("unsafe_mask_add: protected");
        assert!(!path.join(JOURNAL).exists());
        assert!(p.journal.is_none());
        assert_eq!(p.strokes.len(), 1);
        p.submit().unwrap();
        p.failed("timeout");
        assert!(path.join(JOURNAL).exists());
        assert!(p.journal.is_some());
        let pending = p.submit().unwrap();
        p.failed("resource_cleanup_failed: Resource lease cleanup failed after unsafe_mask_add: protected");
        assert!(path.join(JOURNAL).exists());
        assert!(p.journal.is_some());
        assert_eq!(p.submit().unwrap(), pending);
        fs::remove_dir_all(path).unwrap();
    }
    #[test]
    fn successful_result_retains_journal_until_verified_new_snapshot() {
        for (concurrent,guarded) in [(false,false),(true,false),(false,true)] {
        let path = root();
        let size=if guarded {[3000,3000]} else {[16,16]};
        let b = binding(&path, size);
        let r = snap();
        let auth = json!({"authority_hash":"h"});
        let ctx = egui::Context::default();
        let mut p = Refinement::default();
        load(&mut p, &ctx, &b, &r, &auth);
        #[cfg(target_os = "windows")]
        if guarded {p.set_large_guard_available(true);p.experimental_large=true;p.verified_guarded_core=Some(test_core_identity());}
        #[cfg(not(target_os = "windows"))]
        if guarded {fs::remove_dir_all(path).unwrap();continue;}
        p.save_draft_change(vec![stroke(Tool::TargetErase)]);
        let original_scope=p.scope.clone().unwrap();
        let req = p.submit().unwrap();
        let id = format!(
            "mask-refine-{}",
            &format!("{:x}", Sha256::digest(s(&req, "request_id").as_bytes()))[..32]
        );
        let mask = json!({"id":id,"job_id":"j1","base_version":"v1","base_sha256":"a".repeat(64),"parent_mask_id":"m1",
            "parent_mask_sha256":"b".repeat(64),"parent_protection_sha256":"c".repeat(64),"refine_request_id":req["request_id"],
            "refinement_operations":req["operations"],"plan_id":"p1","treatment_id":null,
            "width":size[0],"height":size[1],"refinement_kind":"raster_derived_v1","final_effective_mask":false,
            "mask":{"sha256":"d".repeat(64)},"protection":{"sha256":"e".repeat(64)}});
        assert!(p.complete(&json!({"result":{"mask":mask,"automatic_adoption":false,"final_effective_mask":false}})).is_some());
        assert!(path.join(JOURNAL).exists());
        let mut child = b.clone();
        child["mask_id"] = mask["id"].clone();
        child["mask_sha256"] = json!("d".repeat(64));
        child["protection_sha256"] = json!("e".repeat(64));
        let mut result = r.clone();
        result["mask_id"] = mask["id"].clone();
        if concurrent {write_draft(&original_scope,1,&[stroke(Tool::ProtectAdd)]).unwrap();}
        let snapshot=Some((
            &child,
            &result,
            &[0u8;1024][..],
            &[0u8;256][..],
            &[0u8;256][..],
        ));
        #[cfg(target_os = "windows")]
        if guarded {
            p.verified(snapshot,None);assert!(path.join(JOURNAL).exists());
            let mut other=test_core_identity();other.sha256="b".repeat(64);
            p.verified(snapshot,Some(&other));assert!(path.join(JOURNAL).exists());
            assert!(!read_draft(&original_scope).unwrap().1.is_empty());
            p.verified(snapshot,Some(&test_core_identity()));
        } else {p.verified(snapshot,None);}
        #[cfg(not(target_os = "windows"))]
        p.verified(snapshot,None);
        assert!(!path.join(JOURNAL).exists());
        let remaining=read_draft(&original_scope).unwrap().1;
        assert_eq!(remaining.is_empty(),!concurrent);
        fs::remove_dir_all(path).unwrap();
        }
    }
    #[test]
    fn concurrent_journal_publish_never_replaces_other_request() {
        let root = root();
        let path = root.join(JOURNAL);
        let one = json!({"request":{"request_id":"one"},"payload":"first"});
        let two = json!({"request":{"request_id":"two"},"payload":"second"});
        let (a, b) = std::thread::scope(|scope| {
            let a = scope.spawn(|| persist_journal(&path, &one));
            let b = scope.spawn(|| persist_journal(&path, &two));
            (a.join().unwrap(), b.join().unwrap())
        });
        assert_ne!(a.is_ok(), b.is_ok());
        let saved = read_journal(&path).unwrap().unwrap();
        assert!(saved == one || saved == two);
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn actual_egui_native_brush_press_drag_release_keeps_original_pixels() {
        for ppp in [1.0, 1.25] {
            let path = root();
            let b = binding(&path, [16, 16]);
            let r = snap();
            let auth = json!({"authority_hash":"h"});
            let ctx = egui::Context::default();
            ctx.set_pixels_per_point(ppp);
            let mut p = Refinement::default();
            load(&mut p, &ctx, &b, &r, &auth);
            let frame = |p: &mut Refinement, events: Vec<egui::Event>| {
                let mut out = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 800.0))),
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        let _ = p.ui(ui, &super::super::Settings::default(), &mut None);
                    },
                );
                out.textures_delta.clear();
            };
            let mouse = |pos, pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            frame(&mut p, vec![]);
            let h = p.controls["header"].as_array().unwrap();
            let pos = pos2(
                (h[0].as_f64().unwrap() + h[2].as_f64().unwrap()) as f32 / 2.0,
                (h[1].as_f64().unwrap() + h[3].as_f64().unwrap()) as f32 / 2.0,
            );
            frame(
                &mut p,
                vec![egui::Event::PointerMoved(pos), mouse(pos, true)],
            );
            frame(&mut p, vec![mouse(pos, false)]);
            for _ in 0..4 {
                frame(&mut p, vec![]);
            }
            let c = p.controls["canvas"].as_array().unwrap();
            let origin = pos2(c[0].as_f64().unwrap() as f32, c[1].as_f64().unwrap() as f32);
            let a = origin + vec2(3.2 / ppp, 4.2 / ppp);
            let end = origin + vec2(10.2 / ppp, 8.2 / ppp);
            frame(&mut p, vec![egui::Event::PointerMoved(a), mouse(a, true)]);
            frame(&mut p, vec![egui::Event::PointerMoved(end)]);
            frame(&mut p, vec![mouse(end, false)]);
            assert_eq!(p.strokes.len(), 1);
            assert_eq!(p.strokes[0].points.first(), Some(&[3, 4]));
            assert_eq!(p.strokes[0].points.last(), Some(&[10, 8]));
            let op = stroke_operation(&p.strokes[0], p.crop).unwrap();
            assert_eq!(op["channel"], "target");
            assert_eq!(op["action"], "erase");
            frame(&mut p, vec![egui::Event::PointerMoved(a), mouse(a, true)]);
            frame(
                &mut p,
                vec![egui::Event::PointerMoved(origin - vec2(5.0, 5.0))],
            );
            frame(
                &mut p,
                vec![egui::Event::PointerMoved(end), mouse(end, false)],
            );
            assert_eq!(
                p.strokes.len(),
                1,
                "outside movement cancels rather than drawing along an edge"
            );
            frame(&mut p, vec![egui::Event::PointerMoved(a), mouse(a, true)]);
            frame(
                &mut p,
                vec![egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: vec2(0.0, -20.0),
                    phase: egui::TouchPhase::Move,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
            frame(&mut p, vec![mouse(end, false)]);
            assert_eq!(
                p.strokes.len(),
                1,
                "scroll while drawing cancels the in-progress stroke"
            );
            assert!(!path.join(JOURNAL).exists());
            fs::remove_dir_all(path).unwrap();
        }
    }
    #[test]
    #[ignore = "requires isolated NS_REFINE_FIXTURE and NS_TEST_PYTHON"]
    fn actual_core_saves_new_raster_and_reloads_exact_gray_without_adoption() {
        use std::{
            io::Write,
            process::{Command, Stdio},
        };
        let fixture = PathBuf::from(std::env::var("NS_REFINE_FIXTURE").unwrap());
        let repo = fixture
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .parent()
            .unwrap();
        let data: Value = serde_json::from_slice(&fs::read(&fixture).unwrap()).unwrap();
        let b = &data["binding"];
        let r = &data["result"];
        let ctx = egui::Context::default();
        let mut p = Refinement::default();
        load(&mut p, &ctx, b, r, &json!({"authority_hash":"real-test"}));
        p.save_draft_change(vec![stroke(Tool::TargetErase)]);
        let request = p.submit().unwrap();
        let invoke = |q: &Value| -> Value {
            let mut process = Command::new(std::env::var("NS_TEST_PYTHON").unwrap())
                .args(["-m", "natural_shaping", "request"])
                .current_dir(repo)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            process
                .stdin
                .take()
                .unwrap()
                .write_all(&serde_json::to_vec(q).unwrap())
                .unwrap();
            let output = process.wait_with_output().unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            let response: Value = serde_json::from_slice(&output.stdout).unwrap();
            assert_eq!(response["ok"], true);
            response
        };
        let response = invoke(&request);
        let mask = p.complete(&response).unwrap();
        assert_ne!(mask["id"], b["mask_id"]);
        assert_eq!(response["result"]["automatic_adoption"], false);
        let inspect = invoke(
            &json!({"op":"quality_mask_inspect","project":b["project"],"expected_version":b["source_version"],"job_id":b["job_id"],"mask_id":mask["id"],"rect":[0,0,16,16]}),
        );
        let raw = STANDARD
            .decode(s(&inspect["result"]["outputs"]["target"], "png_base64"))
            .unwrap();
        let gray = image::load(Cursor::new(raw), image::ImageFormat::Png)
            .unwrap()
            .to_luma8();
        assert_eq!(gray.get_pixel(4, 4).0[0], 127);
        assert_eq!(gray.get_pixel(15, 15).0[0], 255);
        let mut child = b.clone();
        child["mask_id"] = mask["id"].clone();
        child["mask_sha256"] = mask["mask"]["sha256"].clone();
        child["protection_sha256"] = mask["protection"]["sha256"].clone();
        p.verified(Some((
            &child,
            &inspect["result"],
            &vec![0; 1024],
            &vec![0; 256],
            &vec![0; 256],
        )), None);
        assert!(!Path::new(s(b, "project")).join(JOURNAL).exists());
        let manifest: Value = serde_json::from_slice(
            &fs::read(Path::new(s(b, "project")).join("project.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(manifest["current_version"], b["source_version"]);
        assert_eq!(manifest["versions"].as_array().unwrap().len(), 1);
    }
    #[test]
    #[cfg(target_os = "windows")]
    #[ignore = "requires NS_GUARDED_EXEC_FIXTURE and NS_TEST_PYTHON: disposable synthetic 9MP project"]
    fn guarded_ui_request_saves_and_verifies_real_core_result() {
        use std::process::{Command, Stdio};
        let fixture=PathBuf::from(std::env::var("NS_GUARDED_EXEC_FIXTURE").unwrap());
        let data:Value=serde_json::from_slice(&fs::read(&fixture).unwrap()).unwrap();let b=&data["binding"];let r=&data["result"];
        let ctx=egui::Context::default();let mut p=Refinement::default();load(&mut p,&ctx,b,r,&json!({"authority_hash":"test"}));
        p.set_large_guard_available(true);p.experimental_large=true;p.save_draft_change(vec![stroke(Tool::TargetErase)]);
        p.verified_guarded_core=Some(test_core_identity());
        let request=p.submit().unwrap();assert_eq!(request["op"],"quality_mask_refine_guarded");
        let invoke=|q:&Value|->Value {
            let mut child=Command::new(std::env::var("NS_TEST_PYTHON").unwrap()).args(["-m","natural_shaping","request"])
                .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
            child.stdin.take().unwrap().write_all(&serde_json::to_vec(q).unwrap()).unwrap();
            let output=child.wait_with_output().unwrap();assert!(output.status.success(),"{}",String::from_utf8_lossy(&output.stderr));
            let result:Value=serde_json::from_slice(&output.stdout).unwrap();assert_eq!(result["ok"],true,"{result}");result
        };
        let response=invoke(&request);let child=p.complete(&response).unwrap();
        assert_ne!(child["id"],b["mask_id"]);assert_eq!(response["result"]["automatic_adoption"],false);
        let inspected=invoke(&json!({"op":"quality_mask_inspect","project":b["project"],"expected_version":b["source_version"],
            "job_id":b["job_id"],"mask_id":child["id"],"rect":[16,16,16,16]}));
        let gray=image::load(Cursor::new(STANDARD.decode(s(&inspected["result"]["outputs"]["target"],"png_base64")).unwrap()),image::ImageFormat::Png).unwrap().to_luma8();
        assert_eq!(gray.get_pixel(4,4).0[0],127);assert_eq!(gray.get_pixel(15,15).0[0],255);
        let mut binding=b.clone();binding["mask_id"]=child["id"].clone();binding["mask_sha256"]=child["mask"]["sha256"].clone();binding["protection_sha256"]=child["protection"]["sha256"].clone();
        p.verified(Some((&binding,&inspected["result"],&vec![0;1024],&vec![0;256],&vec![0;256])),Some(&test_core_identity()));
        assert!(!Path::new(s(b,"project")).join(JOURNAL).exists());
        let manifest:Value=serde_json::from_slice(&fs::read(Path::new(s(b,"project")).join("project.json")).unwrap()).unwrap();
        assert_eq!(manifest["current_version"],b["source_version"]);assert_eq!(manifest["versions"].as_array().unwrap().len(),1);
    }
    #[test]
    #[ignore = "synthetic worst-length editor rasterization timing"]
    fn bounded_synthetic_stroke_rasterization_timing() {
        let stroke = Stroke {
            tool: Tool::TargetErase,
            points: vec![[0, 512], [1023, 512]],
            radius: 64,
            strength: 128,
        };
        let start = std::time::Instant::now();
        let mut encoded = 0;
        for _ in 0..MAX_OPS {
            let op = stroke_operation(&stroke, [0, 0, 1024, 1024]).unwrap();
            encoded += s(&op, "coverage_png_base64").len();
        }
        println!(
            "32 strokes, 1024x1024 crop, radius 64: {:?}; encoded characters {}",
            start.elapsed(),
            encoded
        );
        assert!(encoded <= MAX_B64);
    }
}
#[derive(Clone, Serialize, Deserialize)]
struct Stroke {
    tool: Tool,
    points: Vec<[u32; 2]>,
    radius: u32,
    strength: u8,
}

fn stroke_operation(stroke: &Stroke, crop: [u32; 4]) -> Result<Value, String> {
    let [ox, oy, w, h] = crop;
    if stroke.points.is_empty() || stroke.radius == 0 || stroke.strength == 0 {
        return Err("笔画为空".into());
    }
    let steps: u64 = stroke
        .points
        .windows(2)
        .map(|p| u64::from(p[0][0].abs_diff(p[1][0]).max(p[0][1].abs_diff(p[1][1]))))
        .sum();
    if stroke.points.len() > MAX_STROKE_POINTS || steps > MAX_STROKE_STEPS {
        return Err("单笔过长，请分成较短笔画".into());
    }
    let r = stroke.radius as i32;
    let mut buf = vec![0u8; (w as usize) * (h as usize)];
    let mut stamp = |x: i32, y: i32| {
        for py in (y - r).max(0)..=(y + r).min(h as i32 - 1) {
            let dy = py - y;
            let extent = ((r * r - dy * dy) as f64).sqrt() as i32;
            let left = (x - extent).max(0);
            let right = (x + extent).min(w as i32 - 1);
            if left <= right {
                buf[py as usize * w as usize + left as usize
                    ..py as usize * w as usize + right as usize + 1]
                    .fill(stroke.strength);
            }
        }
    };
    for pair in stroke.points.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let dx = b[0] as i32 - a[0] as i32;
        let dy = b[1] as i32 - a[1] as i32;
        let n = dx.abs().max(dy.abs()).max(1);
        for i in 0..=n {
            stamp(a[0] as i32 + dx * i / n, a[1] as i32 + dy * i / n);
        }
    }
    if stroke.points.len() == 1 {
        stamp(stroke.points[0][0] as i32, stroke.points[0][1] as i32);
    }
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
    for y in 0..h {
        for x in 0..w {
            if buf[y as usize * w as usize + x as usize] != 0 {
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x + 1);
                y1 = y1.max(y + 1);
            }
        }
    }
    if x1 <= x0 || y1 <= y0 {
        return Err("笔画未触及裁片".into());
    }
    let (rw, rh) = (x1 - x0, y1 - y0);
    let mut tight = Vec::with_capacity((rw * rh) as usize);
    for y in y0..y1 {
        tight.extend_from_slice(&buf[(y * w + x0) as usize..(y * w + x1) as usize]);
    }
    let mut png = Vec::new();
    PngEncoder::new(&mut png)
        .write_image(&tight, rw, rh, image::ExtendedColorType::L8)
        .map_err(|e| e.to_string())?;
    let (channel, action) = stroke.tool.fields();
    Ok(
        json!({"channel":channel,"action":action,"rect":[ox+x0,oy+y0,rw,rh],"coverage_png_base64":STANDARD.encode(png)}),
    )
}
fn journal_path(project: &str) -> Result<PathBuf, String> {
    let root = fs::canonicalize(project).map_err(|_| "项目路径不可验证")?;
    if !root.is_dir() {
        return Err("项目路径不可用".into());
    }
    Ok(root.join(JOURNAL))
}
fn read_journal(path: &Path) -> Result<Option<Value>, String> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err("待恢复记录无法读取".into()),
        Ok(m) if !m.file_type().is_file() || m.len() > 2 * 1024 * 1024 => {
            return Err("待恢复记录类型或大小无效".into());
        }
        Ok(_) => {}
    }
    let bytes = fs::read(path).map_err(|_| "待恢复记录无法读取")?;
    let value = serde_json::from_slice(&bytes).map_err(|_| "待恢复记录损坏，不能提交")?;
    Ok(Some(value))
}
fn persist_journal(path: &Path, value: &Value) -> Result<(), String> {
    let bytes = serde_json::to_vec(value).map_err(|_| "待恢复记录编码失败")?;
    if bytes.len()>2*1024*1024 {return Err("待恢复记录过大，未写入".into());}
    let id = s(&value["request"], "request_id");
    if id.is_empty()
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err("待恢复请求标识无效".into());
    }
    static NEXT_TEMP:std::sync::atomic::AtomicU64=std::sync::atomic::AtomicU64::new(0);
    let time=SystemTime::now().duration_since(UNIX_EPOCH).map_err(|_|"系统时间异常")?.as_nanos();
    let sequence=NEXT_TEMP.fetch_add(1,std::sync::atomic::Ordering::Relaxed);
    let temp = path.with_file_name(format!("{JOURNAL}.{id}.{}-{time}-{sequence}.tmp",std::process::id()));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)
        .map_err(|_| "无法建立待恢复临时记录")?;
    let result = file
        .write_all(&bytes)
        .and_then(|_| file.sync_all())
        .and_then(|_| fs::hard_link(&temp, path));
    drop(file);
    let _ = fs::remove_file(temp);
    result.map_err(|_| "待恢复记录无法安全发布；未提交，请检查项目磁盘".to_string())
}
fn request_id(scope: &Value) -> Result<String, String> {
    let time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| "系统时间异常")?
        .as_nanos();
    let bytes =
        serde_json::to_vec(&(scope, time, std::process::id())).map_err(|_| "无法建立请求标识")?;
    Ok(format!(
        "ui-{}",
        &format!("{:x}", Sha256::digest(bytes))[..32]
    ))
}
fn journal_digest(scope:&Value, request:&Value, revision:&Value)->Result<String,String> {
    let data=serde_json::to_vec(&(scope,request,revision)).map_err(|_|"待恢复记录编码失败")?;
    Ok(format!("{:x}",Sha256::digest(data)))
}
fn guarded_journal_digest(scope:&Value, request:&Value, revision:&Value, core:&Value)->Result<String,String> {
    let data=serde_json::to_vec(&(scope,request,revision,core)).map_err(|_|"待恢复记录编码失败")?;
    Ok(format!("{:x}",Sha256::digest(data)))
}
const DRAFT_DIR:&str=".natural-shaping-mask-refine-drafts";
const MAX_DRAFT_REVISIONS:u32=512;
fn draft_location(scope:&Value)->Result<(PathBuf,String),String> {
    let root=fs::canonicalize(s(&scope["binding"],"project")).map_err(|_|"草稿项目路径不可验证")?;
    let directory=root.join(DRAFT_DIR);
    let raw=serde_json::to_vec(scope).map_err(|_|"草稿范围编码失败")?;
    Ok((directory,format!("{:x}",Sha256::digest(raw))))
}
fn ensure_draft_dir(path:&Path)->Result<(),String> {
    match fs::symlink_metadata(path) {
        Ok(m) if m.file_type().is_dir()=>Ok(()),
        Ok(_)=>Err("草稿目录不是安全的普通目录".into()),
        Err(e) if e.kind()==std::io::ErrorKind::NotFound => {
            match fs::create_dir(path) {Ok(())=>Ok(()),Err(e) if e.kind()==std::io::ErrorKind::AlreadyExists => ensure_draft_dir(path),Err(_)=>Err("无法创建草稿目录".into())}
        }
        Err(_)=>Err("无法检查草稿目录".into()),
    }
}
fn draft_digest(scope:&Value,revision:u32,strokes:&[Stroke])->Result<String,String> {
    let raw=serde_json::to_vec(&(scope,revision,strokes)).map_err(|_|"草稿编码失败")?;
    Ok(format!("{:x}",Sha256::digest(raw)))
}
fn read_draft(scope:&Value)->Result<(u32,Vec<Stroke>),String> {
    let (dir,key)=draft_location(scope)?;
    match fs::symlink_metadata(&dir) {
        Err(e) if e.kind()==std::io::ErrorKind::NotFound=>return Ok((0,vec![])),
        Err(_)=>return Err("无法检查草稿目录".into()),
        Ok(m) if !m.file_type().is_dir()=>return Err("草稿目录不是安全的普通目录".into()),
        Ok(_)=>{}
    }
    let prefix=format!("draft-{key}-");let mut revisions=Vec::new();
    for entry in fs::read_dir(&dir).map_err(|_|"无法读取草稿目录")? {
        let entry=entry.map_err(|_|"无法读取草稿记录")?;let name=entry.file_name().to_string_lossy().into_owned();
        let Some(number)=name.strip_prefix(&prefix).and_then(|s|s.strip_suffix(".json")) else{continue};
        let n=number.parse::<u32>().map_err(|_|"草稿编号无效")?;
        if n==0 || n>MAX_DRAFT_REVISIONS {return Err("草稿版本超出限制".into());}
        let metadata=entry.file_type().map_err(|_|"草稿文件无法检查")?;
        if !metadata.is_file(){return Err("草稿文件类型无效".into());}
        revisions.push((n,entry.path()));
    }
    revisions.sort_by_key(|(n,_)|*n);
    if revisions.iter().enumerate().any(|(i,(n,_))|*n!=i as u32+1){return Err("草稿历史不完整或编号重复".into());}
    let Some((revision,path))=revisions.last() else{return Ok((0,vec![]))};
    let metadata=fs::metadata(path).map_err(|_|"草稿文件无法检查")?;
    if metadata.len()>2*1024*1024{return Err("草稿文件过大".into());}
    let record:Value=serde_json::from_slice(&fs::read(path).map_err(|_|"无法读取草稿")?).map_err(|_|"草稿记录损坏")?;
    let strokes:Vec<Stroke>=serde_json::from_value(record["strokes"].clone()).map_err(|_|"草稿笔画损坏")?;
    if record["schema"]!=1 || record["scope"]!=*scope || record["revision"]!=*revision
        || strokes.len()>MAX_OPS || s(&record,"sha256")!=draft_digest(scope,*revision,&strokes)? {
        return Err("草稿范围或内容校验失败".into());
    }
    let width=scope["rect"][2].as_u64().ok_or("草稿裁框无效")?;
    let height=scope["rect"][3].as_u64().ok_or("草稿裁框无效")?;
    if width==0 || height==0 || width>1024 || height>1024
        || strokes.iter().any(|stroke|stroke.radius==0 || stroke.radius>64 || stroke.strength==0
            || stroke.points.is_empty() || stroke.points.len()>MAX_STROKE_POINTS
            || stroke.points.iter().any(|p|u64::from(p[0])>=width || u64::from(p[1])>=height)
            || stroke.points.windows(2).map(|p|u64::from(p[0][0].abs_diff(p[1][0]).max(p[0][1].abs_diff(p[1][1])))).sum::<u64>()>MAX_STROKE_STEPS) {
        return Err("草稿笔画范围无效".into());
    }
    Ok((*revision,strokes))
}
fn write_draft(scope:&Value,expected:u32,strokes:&[Stroke])->Result<u32,String> {
    let (dir,key)=draft_location(scope)?;ensure_draft_dir(&dir)?;
    if read_draft(scope)?.0!=expected {return Err("另一会话已更新草稿，请重新读取；本会话笔画仍保留。".into());}
    let revision=expected.checked_add(1).filter(|n|*n<=MAX_DRAFT_REVISIONS).ok_or("草稿版本达到上限")?;
    let id=format!("d-{}-{revision}",&key[..32]);
    let record=json!({"request":{"request_id":id},"schema":1,"scope":scope,"revision":revision,"strokes":strokes,"sha256":draft_digest(scope,revision,strokes)?});
    persist_journal(&dir.join(format!("draft-{key}-{revision}.json")),&record)?;
    Ok(revision)
}
fn backup_strokes(scope:&Value,strokes:&[Stroke])->Result<String,String> {
    let (dir,_)=draft_location(scope)?;ensure_draft_dir(&dir)?;
    if strokes.is_empty() || strokes.len()>MAX_OPS{return Err("没有可备份的笔画".into());}
    let id=request_id(scope)?;
    let record=json!({"request":{"request_id":id},"schema":1,"scope":scope,"strokes":strokes,"sha256":draft_digest(scope,0,strokes)?});
    persist_journal(&dir.join(format!("backup-{id}.json")),&record)?;Ok(id)
}
fn read_backup(project:&str,id:&str)->Result<(Value,Vec<Stroke>),String> {
    if id.is_empty() || !id.bytes().all(|c|c.is_ascii_alphanumeric()||c==b'-'||c==b'_'){return Err("备份编号无效".into());}
    let root=fs::canonicalize(project).map_err(|_|"草稿项目路径不可验证")?;let dir=root.join(DRAFT_DIR);
    if !fs::symlink_metadata(&dir).map_err(|_|"草稿目录不可读取")?.file_type().is_dir(){return Err("草稿目录无效".into());}
    let record=read_journal(&dir.join(format!("backup-{id}.json")))?.ok_or("备份不存在")?;
    let scope=record["scope"].clone();let strokes:Vec<Stroke>=serde_json::from_value(record["strokes"].clone()).map_err(|_|"备份笔画损坏")?;
    let (expected_dir,_)=draft_location(&scope)?;
    if expected_dir!=dir || record["schema"]!=1 || s(&record["request"],"request_id")!=id
        || strokes.is_empty() || strokes.len()>MAX_OPS || s(&record,"sha256")!=draft_digest(&scope,0,&strokes)? {
        return Err("备份来源或内容校验失败".into());
    }
    let width=scope["rect"][2].as_u64().ok_or("备份裁框无效")?;let height=scope["rect"][3].as_u64().ok_or("备份裁框无效")?;
    if width==0 || height==0 || width>1024 || height>1024 || strokes.iter().any(|s|s.radius==0 || s.radius>64 || s.strength==0 || s.points.is_empty() || s.points.len()>MAX_STROKE_POINTS || s.points.iter().any(|p|u64::from(p[0])>=width||u64::from(p[1])>=height) || s.points.windows(2).map(|p|u64::from(p[0][0].abs_diff(p[1][0]).max(p[0][1].abs_diff(p[1][1])))).sum::<u64>()>MAX_STROKE_STEPS){return Err("备份笔画范围无效".into());}
    Ok((scope,strokes))
}
fn draft_history(project:&str)->Result<Vec<Value>,String> {
    let root=fs::canonicalize(project).map_err(|_|"草稿项目路径不可验证")?;
    let dir=root.join(DRAFT_DIR);
    match fs::symlink_metadata(&dir) {Err(e) if e.kind()==std::io::ErrorKind::NotFound=>return Ok(vec![]),
        Ok(m) if m.file_type().is_dir()=>{},_=>return Err("草稿目录不可读取".into())}
    let mut newest=std::collections::BTreeMap::<String,(u32,PathBuf)>::new();let mut backups=Vec::new();let mut count=0usize;
    for entry in fs::read_dir(&dir).map_err(|_|"无法读取草稿历史")? {
        let entry=entry.map_err(|_|"草稿历史读取失败")?;let name=entry.file_name().to_string_lossy().into_owned();
        if let Some(id)=name.strip_prefix("backup-").and_then(|s|s.strip_suffix(".json")) {backups.push(id.to_string());continue;}
        let Some(rest)=name.strip_prefix("draft-").and_then(|s|s.strip_suffix(".json")) else{continue};
        count+=1;if count>4096{return Err("草稿历史过多，请先整理项目".into())};
        let Some((key,number))=rest.rsplit_once('-') else{return Err("草稿文件名无效".into())};
        let revision=number.parse::<u32>().map_err(|_|"草稿版本无效")?;
        if key.len()!=64 || !key.bytes().all(|c|c.is_ascii_hexdigit()) || revision==0 || revision>MAX_DRAFT_REVISIONS || !entry.file_type().map_err(|_|"草稿文件无效")?.is_file(){return Err("草稿文件无效".into());}
        if newest.get(key).is_none_or(|(old,_)|revision>*old){newest.insert(key.into(),(revision,entry.path()));}
    }
    let mut result=Vec::new();
    for (key,(revision,path)) in newest {
        if fs::metadata(&path).map_err(|_|"草稿文件无效")?.len()>2*1024*1024{return Err("草稿文件过大".into());}
        let record:Value=serde_json::from_slice(&fs::read(path).map_err(|_|"草稿读取失败")?).map_err(|_|"草稿记录损坏")?;
        let scope=&record["scope"];let (record_dir,computed)=draft_location(scope)?;
        if computed!=key || record_dir!=dir || fs::canonicalize(s(&scope["binding"],"project")).ok().as_ref()!=Some(&root){return Err("草稿来源与项目不符".into());}
        let (actual,strokes)=read_draft(scope)?;if actual!=revision{return Err("草稿版本不一致".into());}
        if !strokes.is_empty(){result.push(json!({"source_version":scope["binding"]["source_version"],"mask_id":scope["binding"]["mask_id"],"plan_id":scope["binding"]["plan_id"],"rect":scope["rect"],"stroke_count":strokes.len(),"revision":revision}));}
    }
    if backups.len()>4096{return Err("草稿备份过多，请先整理项目".into());}
    for id in backups {let (scope,strokes)=read_backup(project,&id)?;result.push(json!({"source_version":scope["binding"]["source_version"],"mask_id":scope["binding"]["mask_id"],"plan_id":scope["binding"]["plan_id"],"rect":scope["rect"],"stroke_count":strokes.len(),"backup_id":id,"scope":scope}));}
    Ok(result)
}

pub struct Refinement {
    scope: Option<Value>,
    snapshot: Value,
    images: Vec<TextureHandle>,
    view: usize,
    crop: [u32; 4],
    strokes: Vec<Stroke>,
    active: Option<Stroke>,
    tool: Tool,
    radius: u32,
    strength: u8,
    active_origin: Option<(Pos2, f32)>,
    draft_revision:u32,
    draft_error:bool,
    empty_change_failed:bool,
    stranded:Vec<(Value,Vec<Stroke>,u32)>,
    project:String,
    history:Vec<Value>,
    history_loaded:bool,
    journal: Option<Value>,
    inflight: bool,
    message: String,
    error: bool,
    result: Value,
    verify_pending: Option<(Value, Value)>,
    controls: Value,
    large_guard_available: bool,
    experimental_large: bool,
    verified_guarded_core: Option<super::GuardedCoreIdentity>,
}
impl Default for Refinement {
    fn default() -> Self {
        Self {
            scope: None,
            snapshot: Value::Null,
            images: vec![],
            view: 0,
            crop: [0, 0, 0, 0],
            strokes: vec![],
            active: None,
            active_origin: None,
            draft_revision:0,
            draft_error:false,
            empty_change_failed:false,
            stranded:vec![],
            project:String::new(),
            history:vec![],
            history_loaded:false,
            tool: Tool::TargetErase,
            radius: 6,
            strength: 255,
            journal: None,
            inflight: false,
            message: String::new(),
            error: false,
            result: Value::Null,
            verify_pending: None,
            controls: json!({}),
            large_guard_available: false,
            experimental_large: false,
            verified_guarded_core: None,
        }
    }
}
impl Refinement {
    pub(crate) fn can_read_crop(&self) -> bool {
        self.active.is_none() && self.active_origin.is_none() && !self.draft_error && self.stranded.is_empty()
            && !self.inflight && self.verify_pending.is_none()
    }
    pub(crate) fn can_change_crop(&self, project: &str) -> bool {
        if !self.can_read_crop() || self.journal.is_some() { return false; }
        let Ok(path)=journal_path(project) else {return false};
        matches!(fs::symlink_metadata(path), Err(e) if e.kind()==std::io::ErrorKind::NotFound)
    }
    pub(crate) fn pending_recovery_crop(&self, project: &str, binding: Option<&Value>, authority: Option<&Value>) -> Option<[u32;4]> {
        if !self.can_read_crop() {return None;}
        let path=journal_path(project).ok()?;let journal=read_journal(&path).ok().flatten()?;
        let scope=journal.get("scope")?;let request=journal.get("request")?;let revision=journal.get("draft_revision")?;
        if scope.get("binding")? != binding? || scope.get("authority")? != authority?
            || scope["snapshot"] != "saved_target_and_protection_only" || revision.as_u64().is_none() {return None;}
        let hash=if journal["schema"]==2 && s(request,"op")=="quality_mask_refine" && !requires_pinned_core(request) {
            journal_digest(scope,request,revision).ok()?
        } else if journal["schema"]==3 && matches!(s(request,"op"),"quality_mask_refine"|"quality_mask_refine_guarded") && requires_pinned_core(request) {
            let _:super::GuardedCoreIdentity=serde_json::from_value(journal.get("core")?.clone()).ok()?;
            guarded_journal_digest(scope,request,revision,&journal["core"]).ok()?
        } else {return None};
        if s(&journal,"sha256")!=hash {return None;}
        let rect=scope.get("rect")?.as_array()?;
        if rect.len()!=4 {return None;}
        let r=[u32::try_from(rect[0].as_u64()?).ok()?,u32::try_from(rect[1].as_u64()?).ok()?,u32::try_from(rect[2].as_u64()?).ok()?,u32::try_from(rect[3].as_u64()?).ok()?];
        let native=&binding?["native_size"];let (w,h)=(native[0].as_u64()?,native[1].as_u64()?);
        if r[2]==0 || r[3]==0 || r[2]>1024 || r[3]>1024 || u64::from(r[0])+u64::from(r[2])>w || u64::from(r[1])+u64::from(r[3])>h {return None;}
        Some(r)
    }
    #[cfg(test)]
    pub(crate) fn pending_reinspection_fixture(child: &Value, core: &super::GuardedCoreIdentity, guarded: bool) -> Self {
        let mut parent=child.clone();parent["mask_id"]=json!("parent");
        let scope=json!({"binding":parent,"rect":[1,2,4,3],"snapshot":"saved_target_and_protection_only","authority":{}});
        let request=json!({"op":if guarded {"quality_mask_refine_guarded"} else {"quality_mask_refine"},"request_id":"ui-callback-test"});
        let revision=json!(0);let encoded=serde_json::to_value(core).unwrap();
        let journal=if guarded {json!({"schema":3,"scope":scope,"request":request,"draft_revision":revision,"core":encoded,
            "sha256":guarded_journal_digest(&scope,&request,&revision,&encoded).unwrap()})}
            else {json!({"schema":2,"scope":scope,"request":request,"draft_revision":revision,"sha256":journal_digest(&scope,&request,&revision).unwrap()})};
        persist_journal(&journal_path(s(child,"project")).unwrap(),&journal).unwrap();
        let mask=json!({"id":child["mask_id"],"mask":{"sha256":child["mask_sha256"]},"protection":{"sha256":child["protection_sha256"]}});
        Self {journal:Some(journal.clone()),verify_pending:Some((journal,mask)),..Default::default()}
    }
    pub fn guard(&mut self, snapshot: Option<RefineSnapshot<'_>>, authority: Option<&Value>) {
        let next=snapshot.zip(authority).map(|((binding,result,_,_,_),authority)|json!({"binding":binding,"rect":result["rect"],"snapshot":result["snapshot"],"authority":authority}));
        if self.scope.is_some() && self.scope != next {
            if self.draft_error && (!self.strokes.is_empty() || self.empty_change_failed) && let Some(scope)=self.scope.as_ref() {
                self.stranded.push((scope.clone(),self.strokes.clone(),self.draft_revision));
            }
            self.scope = None;
            self.images.clear();
            self.active = None;
            self.active_origin = None;
            self.experimental_large = false;
            self.strokes.clear();
            self.draft_revision=0;self.draft_error=false;self.empty_change_failed=false;
            self.inflight = false;
            self.message = "源、方案或父蒙版已变；旧请求保留，不能用于当前范围。".into();
        }
    }
    pub fn sync(
        &mut self,
        snapshot: Option<RefineSnapshot<'_>>,
        authority: Option<&Value>,
        project:&str,
        ctx: &egui::Context,
    ) {
        if self.project!=project {self.history.clear();self.history_loaded=false;self.project=project.to_string();}
        let scope=snapshot.zip(authority).map(|((binding,result,_,_,_),authority)|json!({"binding":binding,"rect":result["rect"],"snapshot":result["snapshot"],"authority":authority}));
        if self.scope == scope {
            return;
        }
        // A UI frame can invalidate the crop and call sync before the host's
        // next guard. Preserve any write-failed strokes on this path too.
        self.guard(snapshot,authority);
        if self.scope == scope {return;}
        self.scope = scope;
        self.snapshot = Value::Null;
        self.images.clear();
        self.strokes.clear();
        self.draft_revision=0;self.draft_error=false;self.empty_change_failed=false;
        self.active = None;
        self.active_origin = None;
        self.journal = None;
        self.inflight = false;
        self.result = Value::Null;
        if let Some((binding, result, pixels, target, protection)) =
            snapshot.filter(|_| authority.is_some())
        {
            let Some(rect) = result["rect"].as_array().filter(|r| r.len() == 4) else {
                return;
            };
            let mut c = [0u32; 4];
            for (i, v) in rect.iter().enumerate() {
                let Some(v) = v.as_u64().and_then(|v| u32::try_from(v).ok()) else {
                    return;
                };
                c[i] = v;
            }
            let n = c[2] as usize * c[3] as usize;
            if c[2] == 0
                || c[3] == 0
                || pixels.len() != n * 4
                || target.len() != n
                || protection.len() != n
            {
                return;
            }
            self.crop = c;
            self.snapshot = result.clone();
            self.images.push(ctx.load_texture(
                "refine-overlay",
                egui::ColorImage::from_rgba_unmultiplied([c[2] as usize, c[3] as usize], pixels),
                egui::TextureOptions::NEAREST,
            ));
            for (name, gray) in [("refine-target", target), ("refine-protection", protection)] {
                let rgba: Vec<u8> = gray.iter().flat_map(|v| [*v, *v, *v, 255]).collect();
                self.images.push(ctx.load_texture(
                    name,
                    egui::ColorImage::from_rgba_unmultiplied([c[2] as usize, c[3] as usize], &rgba),
                    egui::TextureOptions::NEAREST,
                ));
            }
            if let Some(scope)=self.scope.as_ref() {
                match read_draft(scope) {
                    Ok((revision,strokes))=>{self.draft_revision=revision;self.strokes=strokes;if !self.strokes.is_empty(){self.message="已恢复此源图和裁片的未提交草稿。".into();}},
                    Err(e)=>{self.draft_error=true;self.error=true;self.message=e;}
                }
            }
            if let Ok(path) = journal_path(s(binding, "project")) {
                match read_journal(&path) {
                    Ok(Some(j)) => {
                        self.journal = Some(j);
                        self.message = "发现待恢复请求；仅可在原父蒙版和原方案下原样重试。".into();
                    }
                    Ok(None) => {}
                    Err(e) => {
                        self.error = true;
                        self.message = e;
                    }
                }
            }
        }
    }
    fn native_pixels(&self) -> Option<u64> {
        let size = &self.scope.as_ref()?["binding"]["native_size"];
        let (w, h) = size[0].as_u64().zip(size[1].as_u64())?;
        if w == 0 || h == 0 { return None; }
        w.checked_mul(h)
    }
    pub fn set_large_guard_available(&mut self, available: bool) {
        self.large_guard_available = available && cfg!(target_os = "windows");
        if !self.large_guard_available {
            self.verified_guarded_core = None;
            let cancel_large_stroke = self.experimental_large;
            self.experimental_large = false;
            if cancel_large_stroke {
                self.active = None;
                self.active_origin = None;
            }
        }
    }
    fn preflight_large_guard(&mut self, settings: &super::Settings, guarded_core: &mut Option<super::GuardedCoreIdentity>) -> bool {
        let large = self.request_operation().ok() == Some("quality_mask_refine_guarded");
        let erase = self.journal.as_ref().is_some_and(|j| j["request"]["allow_protection_erase"] == true)
            || (self.journal.is_none() && self.strokes.iter().any(|stroke|stroke.tool == Tool::ProtectErase));
        if !large && !erase { return true; }
        if erase && self.snapshot["_ui_user_protection_erase_supported"] != true {
            self.error=true;
            self.message="当前核心未确认支持擦除用户保护；草稿和待恢复请求保留。".into();
            return false;
        }
        if guarded_core.is_some() && super::guarded_core_identity(settings).ok().as_ref() == guarded_core.as_ref() {
            self.verified_guarded_core=guarded_core.clone();return true;
        }
        *guarded_core=None;
        if large { self.set_large_guard_available(false); }
        self.error=true;
        self.message="核心已改变，请重新读取蒙版；已画草稿和待恢复请求保留。".into();
        false
    }
    fn request_operation(&self) -> Result<&'static str, String> {
        match self.native_pixels() {
            Some(n) if n <= MAX_PIXELS => Ok("quality_mask_refine"),
            Some(n) if n <= MAX_EXPERIMENTAL_PIXELS && self.large_guard_available && self.experimental_large => Ok("quality_mask_refine_guarded"),
            _ => Err("当前图像暂不能提交蒙版修正；草稿仍保留。".into()),
        }
    }
    fn can_edit(&self) -> bool {
        self.request_operation().is_ok() && self.images.len() == 3
            && !self.inflight
            && !self.draft_error
            && self.stranded.is_empty()
    }
    fn save_draft_change(&mut self,strokes:Vec<Stroke>) {
        let Some(scope)=self.scope.as_ref() else {return};
        match write_draft(scope,self.draft_revision,&strokes) {
            Ok(revision)=>{self.draft_revision=revision;self.strokes=strokes;self.draft_error=false;self.empty_change_failed=false;},
            Err(e)=>{self.empty_change_failed=strokes.is_empty();self.strokes=strokes;self.draft_error=true;self.error=true;self.message=if self.empty_change_failed {format!("{e}；清空草稿未成功，可放弃本次清空并重新读取。") }else{format!("{e}；笔画仍在内存，需先重试保存草稿。")};}
        }
    }
    // An empty failed change carries no unsaved strokes. Explicit abandonment
    // only reads the current revision; it must never publish a competing one.
    fn abandon_empty_change(&mut self)->Result<(),String> {
        if !self.draft_error || !self.empty_change_failed || !self.strokes.is_empty() {
            return Err("没有可放弃的空变更；非空笔画请先备份。".into());
        }
        let scope=self.scope.as_ref().ok_or("原范围不可用")?;
        let (revision,strokes)=read_draft(scope)?;
        self.draft_revision=revision;self.strokes=strokes;self.draft_error=false;self.empty_change_failed=false;
        self.error=false;self.message="已放弃未成功的清空操作，重新读取当前草稿；未覆盖其他会话。".into();
        Ok(())
    }
    fn abandon_stranded_empty(&mut self)->Result<(),String> {
        if !self.stranded.first().is_some_and(|(_,strokes,_)|strokes.is_empty()) {
            return Err("没有可放弃的空变更；非空笔画请先备份。".into());
        }
        self.stranded.remove(0);
        self.error=false;self.message="已放弃原范围未成功的清空操作；未改写任何草稿。".into();
        Ok(())
    }
    fn make_request(&self) -> Result<Value, String> {
        let scope = self.scope.as_ref().ok_or("请先读取已保存蒙版裁片")?;
        let b = &scope["binding"];
        if !self.can_edit() || self.strokes.is_empty() || self.strokes.len() > MAX_OPS {
            return Err("没有可提交的笔画或图像超过安全试验大小".into());
        }
        let (revision,saved)=read_draft(scope)?;
        if revision!=self.draft_revision || serde_json::to_value(&saved).ok()!=serde_json::to_value(&self.strokes).ok() {
            return Err("草稿已由其他会话改变；当前笔画保留，请重新核对。".into());
        }
        let mut ops = Vec::new();
        let (mut area, mut encoded) = (0u64, 0usize);
        for stroke in &self.strokes {
            let op = stroke_operation(stroke, self.crop)?;
            area += op["rect"][2].as_u64().unwrap_or(0) * op["rect"][3].as_u64().unwrap_or(0);
            encoded += s(&op, "coverage_png_base64").len();
            ops.push(op);
        }
        if area > MAX_AREA || encoded > MAX_B64 {
            return Err("笔画面积或覆盖数据超过核心限制；请撤销部分笔画".into());
        }
        let erase_protection = self.strokes.iter().any(|stroke| stroke.tool == Tool::ProtectErase);
        if erase_protection && self.strokes.iter().any(|stroke| stroke.tool == Tool::TargetAdd) {
            return Err("请先另存并检查保护修正，再增加修改范围。".into());
        }
        let mut request = json!({"op":self.request_operation()?,"project":b["project"],"expected_version":b["source_version"],"job_id":b["job_id"],"parent_mask_id":b["mask_id"],"parent_mask_sha256":b["mask_sha256"],"parent_protection_sha256":b["protection_sha256"],"request_id":request_id(scope)?,"operations":ops});
        if erase_protection { request["allow_protection_erase"] = json!(true); }
        Ok(request)
    }
    fn submit(&mut self) -> Result<Value, String> {
        if !self.can_edit() {
            return Err("无法在当前源图提交栅格修正".into());
        }
        let scope = self.scope.as_ref().ok_or("缺少父蒙版")?;
        let path = journal_path(s(&scope["binding"], "project"))?;
        let guarded = self.request_operation()? == "quality_mask_refine_guarded";
        let pinned = guarded || self.journal.as_ref().is_some_and(|j| j["request"]["allow_protection_erase"] == true)
            || (self.journal.is_none() && self.strokes.iter().any(|stroke|stroke.tool == Tool::ProtectErase));
        let core = if pinned { Some(serde_json::to_value(self.verified_guarded_core.as_ref().ok_or("核心身份或保护擦除能力未确认，草稿保留")?).map_err(|_|"核心身份不可编码")?) } else { None };
        let j = if let Some(j) = &self.journal {
            j.clone()
        } else {
            if read_journal(&path)?.is_some() {
                return Err("存在其他待恢复请求，请先读取原父蒙版".into());
            }
            let request = self.make_request()?;
            let revision=json!(self.draft_revision);
            let j = if let Some(core) = &core {
                let hash=guarded_journal_digest(scope,&request,&revision,core)?;
                json!({"schema":3,"scope":scope,"request":request,"draft_revision":revision,"core":core,"sha256":hash})
            } else {
                let hash=journal_digest(scope,&request,&revision)?;
                json!({"schema":2,"scope":scope,"request":request,"draft_revision":revision,"sha256":hash})
            };
            persist_journal(&path, &j)?;
            j
        };
        if j["scope"] != *scope || j["draft_revision"].as_u64().is_none() {
            return Err("待恢复请求不属于当前父蒙版、裁片或方案".into());
        }
        let digest = if pinned {
            if j["schema"] != 3 || core.as_ref() != j.get("core") { return Err("待恢复请求的核心身份不同或缺失，记录已保留。".into()); }
            guarded_journal_digest(&j["scope"],&j["request"],&j["draft_revision"],&j["core"])?
        } else {
            if j["schema"] != 2 { return Err("待恢复记录格式不匹配，记录已保留。".into()); }
            journal_digest(&j["scope"],&j["request"],&j["draft_revision"])?
        };
        if s(&j,"sha256")!=digest {return Err("待恢复记录内容校验失败".into());}
        if read_journal(&path)?.as_ref() != Some(&j) {
            return Err("待恢复记录已改变，未提交".into());
        }
        let req = &j["request"];
        let b = &scope["binding"];
        // Never rewrite a persisted request: an old unguarded large-image
        // journal must remain recoverable evidence, not bypass admission.
        if s(req, "op") != self.request_operation()?
            || req["project"] != b["project"]
            || req["expected_version"] != b["source_version"]
            || req["job_id"] != b["job_id"]
            || req["parent_mask_id"] != b["mask_id"]
            || req["parent_mask_sha256"] != b["mask_sha256"]
            || req["parent_protection_sha256"] != b["protection_sha256"]
            || s(req, "request_id").is_empty()
            || !req["operations"].is_array()
        {
            return Err("待恢复请求内容与父蒙版不一致".into());
        }
        self.journal = Some(j.clone());
        self.inflight = true;
        self.error = false;
        self.message = "正在另存；中断后将使用相同请求重试。".into();
        Ok(req.clone())
    }
    pub fn failed(&mut self, message: &str) {
        self.inflight = false;
        self.error = true;
        // This specific core error is raised before publishing any record or
        // asset. Other errors may occur after publication and must be retried
        // byte-for-byte using the existing journal.
        if message.starts_with("unsafe_mask_add:")
            && let (Some(j), Some(scope)) = (&self.journal, &self.scope)
            && let Ok(path) = journal_path(s(&scope["binding"], "project"))
            && read_journal(&path).ok().flatten().as_ref() == Some(j)
            && fs::remove_file(path).is_ok()
        {
            self.journal = None;
            self.message = format!("{message}；核心已在保存前拒绝，请撤销或调整笔画。");
            return;
        }
        self.message = format!("{message}；待恢复请求保留，只能原样重试。");
    }
    pub fn complete(&mut self, response: &Value) -> Option<Value> {
        self.inflight = false;
        let j = self.journal.as_ref()?;
        let scope = self.scope.as_ref()?;
        let req = &j["request"];
        let m = &response["result"]["mask"];
        let expected_id = format!(
            "mask-refine-{}",
            &format!("{:x}", Sha256::digest(s(req, "request_id").as_bytes()))[..32]
        );
        let valid_sha = |value: &Value| {
            let h = s(value, "sha256");
            h.len() == 64
                && h.bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        };
        let same = j["scope"] == *scope
            && m["job_id"] == req["job_id"]
            && m["base_version"] == req["expected_version"]
            && m["parent_mask_id"] == req["parent_mask_id"]
            && m["parent_mask_sha256"] == req["parent_mask_sha256"]
            && m["parent_protection_sha256"] == req["parent_protection_sha256"]
            && m["refine_request_id"] == req["request_id"]
            && m["refinement_operations"] == req["operations"]
            && m["base_sha256"] == scope["binding"]["source_sha256"]
            && m["plan_id"] == scope["binding"]["plan_id"]
            && m["treatment_id"] == scope["binding"]["treatment_id"]
            && s(m, "id") == expected_id
            && m["id"] != req["parent_mask_id"]
            && m["width"] == scope["binding"]["native_size"][0]
            && m["height"] == scope["binding"]["native_size"][1]
            && m["refinement_kind"] == "raster_derived_v1"
            && m["final_effective_mask"] == false
            && valid_sha(&m["mask"])
            && valid_sha(&m["protection"])
            && response["result"]["automatic_adoption"] == false
            && response["result"]["final_effective_mask"] == false;
        if !same {
            self.error = true;
            self.message = "保存返回与原请求不一致；待恢复记录保留。".into();
            return None;
        }
        self.verify_pending = Some((j.clone(), m.clone()));
        self.result = m.clone();
        self.message = format!("已另存蒙版 {}；正在读取实际保存灰度。", s(m, "id"));
        Some(m.clone())
    }
    pub fn verified(&mut self, snapshot: Option<RefineSnapshot<'_>>, inspection_core: Option<&super::GuardedCoreIdentity>) {
        let Some((journal, mask)) = self.verify_pending.as_ref() else {
            return;
        };
        if requires_pinned_core(&journal["request"]) {
            let core = inspection_core.and_then(|identity| serde_json::to_value(identity).ok());
            let valid = journal["schema"] == 3 && core.as_ref() == journal.get("core")
                && guarded_journal_digest(&journal["scope"], &journal["request"], &journal["draft_revision"], &journal["core"])
                    .ok().is_some_and(|hash| s(journal,"sha256") == hash);
            if !valid {
                self.error = true;
                self.message = "重新读取时核心身份不同或不可确认；待恢复记录和草稿保留。".into();
                return;
            }
        }
        let Some((binding, result, _, _, _)) = snapshot else {
            return;
        };
        let parent = &journal["scope"]["binding"];
        if binding["mask_id"] != mask["id"]
            || binding["job_id"] != parent["job_id"]
            || binding["source_version"] != parent["source_version"]
            || binding["source_sha256"] != parent["source_sha256"]
            || binding["plan_id"] != parent["plan_id"]
            || binding["treatment_id"] != parent["treatment_id"]
            || binding["mask_sha256"] != mask["mask"]["sha256"]
            || binding["protection_sha256"] != mask["protection"]["sha256"]
            || result["mask_id"] != mask["id"]
        {
            return;
        }
        let removed = journal_path(s(parent, "project")).and_then(|path| {
            if read_journal(&path)?.as_ref() != Some(journal) {
                return Err("待恢复记录已改变".into());
            }
            let expected=journal["draft_revision"].as_u64().and_then(|v|u32::try_from(v).ok()).ok_or("待恢复草稿版本无效")?;
            let (current,strokes)=read_draft(&journal["scope"])?;
            if current==expected && !strokes.is_empty() {write_draft(&journal["scope"],current,&[])?;}
            fs::remove_file(path).map_err(|_| "无法清理已验证的待恢复记录".to_string())
        });
        match removed {
            Ok(()) => {
                self.message = format!("新蒙版 {} 已重新读取，可继续检查。", s(mask, "id"));
                self.journal = None;
                self.verify_pending = None;
            }
            Err(e) => {
                self.error = true;
                self.message = e;
            }
        }
    }
    pub fn inspect(&self) -> Value {
        json!({"enabled":self.can_edit(),"experimental_large_available":self.large_guard_available,"experimental_large_enabled":self.experimental_large,"operations":self.strokes.len(),"inflight":self.inflight,"recovery":self.journal.is_some(),"result":self.result,"message":self.message,"error":self.error,"controls":self.controls,"stranded":self.stranded.len()})
    }
    #[cfg(test)]
    pub fn fake_failed_draft_for_reset_test(&mut self) {
        self.scope=Some(json!({"binding":{"project":"synthetic"}}));
        self.strokes=vec![Stroke{tool:Tool::TargetErase,points:vec![[1,1]],radius:1,strength:255}];
        self.draft_error=true;
    }
    #[cfg(test)]
    pub fn fake_failed_empty_draft_for_reset_test(&mut self) {
        self.scope=Some(json!({"binding":{"project":"synthetic"}}));
        self.strokes.clear();self.draft_error=true;self.empty_change_failed=true;
    }
    pub(crate) fn ui(&mut self, ui: &mut egui::Ui, settings: &super::Settings, guarded_core: &mut Option<super::GuardedCoreIdentity>) -> Option<Value> {
        let mut request = None;
        self.controls = json!({});
        let header=egui::CollapsingHeader::new("基于已保存栅格另存局部修正").id_salt("mask-raster-refine").show(ui,|ui| {
            ui.label("底图可切换已保存叠图与灰度；彩色轨迹是待提交位置，不是最终有效蒙版。指针移出裁片会取消当前笔画。");
            if super::USER_ERASE_RUNTIME_BINDING_READY {
                ui.small("擦除保护仅作用于非强制保护，确认方案的强制保护会保留。请先另存并重新检查，再增加修改范围；原有被保护遮住的修改范围可能显现。此功能需要支持该能力的新核心。");
            }
            if ui.button("查看本地未提交草稿").clicked() {
                match draft_history(&self.project) {Ok(items)=>{self.history=items;self.history_loaded=true;},Err(e)=>{self.error=true;self.message=e;}}
            }
            if self.history_loaded {
                if self.history.is_empty(){ui.label("没有未提交的本地草稿。");}
                for item in self.history.clone() {
                    ui.small(format!("源 {} · 蒙版 {} · 方案 {} · 裁框 {} · 笔画 {}；需返回原范围才能继续。",s(&item,"source_version"),s(&item,"mask_id"),s(&item,"plan_id"),item["rect"],item["stroke_count"]));
                    if let Some(id)=item["backup_id"].as_str() {
                        let allowed=self.scope.as_ref()==Some(&item["scope"]) && self.strokes.is_empty() && self.can_edit() && self.journal.is_none();
                        if ui.add_enabled(allowed,egui::Button::new("恢复此独立备份到空草稿")).clicked(){
                            match read_backup(&self.project,id) {Ok((scope,strokes)) if self.scope.as_ref()==Some(&scope)=>self.save_draft_change(strokes),Ok(_)=>{self.error=true;self.message="备份范围已变，不能恢复。".into();},Err(e)=>{self.error=true;self.message=e;}}
                        }
                    }
                }
            }
            if !self.stranded.is_empty() {
                let empty=self.stranded[0].1.is_empty();
                ui.colored_label(Color32::LIGHT_RED,if empty {"原范围清空操作未成功；可放弃此次空变更，不会改写其他会话草稿。"} else {"有未成功落盘的原范围笔画仍在内存；请重试保存草稿或另存备份。"});
                let same_project=fs::canonicalize(&self.project).ok().zip(fs::canonicalize(s(&self.stranded[0].0["binding"],"project")).ok()).is_some_and(|(a,b)|a==b);
                if !same_project {ui.small("请先切回原项目后重试保存。 ");}
                if ui.add_enabled(same_project,egui::Button::new("重试保存原范围草稿")).clicked() {
                    let (scope,strokes,revision)=self.stranded[0].clone();
                    match write_draft(&scope,revision,&strokes) {Ok(_)=>{self.stranded.remove(0);},Err(e)=>{self.error=true;self.message=e;}}
                }
                if !empty && ui.add_enabled(same_project,egui::Button::new("将内存笔画另存为独立备份")).clicked() {
                    let (scope,strokes,_)=self.stranded[0].clone();
                    match backup_strokes(&scope,&strokes) {Ok(id)=>{self.stranded.remove(0);self.history_loaded=false;self.message=format!("内存笔画已另存备份 {id}；返回原范围后可恢复。");},Err(e)=>{self.error=true;self.message=e;}}
                }
                if empty && ui.button("放弃原范围未成功的清空操作").clicked() && let Err(e)=self.abandon_stranded_empty(){self.error=true;self.message=e;}
            }
            if self.scope.is_none(){
                if journal_path(&self.project).ok().and_then(|p|p.parent().map(|v|v.join(DRAFT_DIR))).is_some_and(|p|p.is_dir()) {
                    ui.colored_label(Color32::YELLOW,"项目含本地草稿历史；重新选择原源版本、蒙版及裁片可恢复对应未提交笔画。");
                }
                ui.colored_label(Color32::YELLOW,"先读取当前已保存蒙版的原尺寸裁片。");return;
            }
            if self.native_pixels().is_some_and(|n| n > MAX_PIXELS && n <= MAX_EXPERIMENTAL_PIXELS) {
                let changed = ui.add_enabled(self.large_guard_available && !self.inflight,
                    egui::Checkbox::new(&mut self.experimental_large, "启用大图蒙版实验")).changed();
                if changed { self.active = None; self.active_origin = None; }
                ui.small("大图另存会检查当前可用内存与磁盘；资源不足时草稿保留，可稍后重试。其他任务仍可能同时占用资源。");
                if !self.large_guard_available { ui.colored_label(Color32::YELLOW,"大图实验核心不可用；当前只可查看。"); }
            }
            if !self.can_edit(){ui.colored_label(Color32::YELLOW,"当前范围暂不能另存；可查看已保存蒙版和保留的草稿。");}
            if !self.message.is_empty(){ui.colored_label(if self.error {Color32::LIGHT_RED}else{ui.visuals().text_color()},&self.message);}
            if self.draft_error {
                if ui.button("重试保存当前草稿").clicked(){self.save_draft_change(self.strokes.clone());}
                if self.empty_change_failed && ui.button("放弃未成功的清空并重新读取当前草稿").clicked() && let Err(e)=self.abandon_empty_change(){self.error=true;self.message=e;}
                if !self.strokes.is_empty() && ui.button("将当前内存笔画另存独立备份").clicked()
                    && let Some(scope)=self.scope.clone() {
                    match backup_strokes(&scope,&self.strokes) {
                        Ok(id)=>{self.history_loaded=false;match read_draft(&scope) {
                            Ok((revision,strokes))=>{self.draft_revision=revision;self.strokes=strokes;self.draft_error=false;self.empty_change_failed=false;self.message=format!("内存笔画已备份 {id}，已载入当前草稿。");},
                            Err(e)=>{self.message=format!("内存笔画已备份 {id}；当前草稿仍不可读取：{e}");}
                        }},
                        Err(e)=>{self.error=true;self.message=e;}
                    }
                }
            }
            ui.add_enabled_ui(self.can_edit() && self.journal.is_none(),|ui| {
                ui.horizontal(|ui| {ui.selectable_value(&mut self.tool,Tool::TargetAdd,"增加修改");ui.selectable_value(&mut self.tool,Tool::TargetErase,"擦除修改");ui.selectable_value(&mut self.tool,Tool::ProtectAdd,"增加保护");
                    if super::USER_ERASE_RUNTIME_BINDING_READY {
                        ui.add_enabled(self.snapshot["_ui_user_protection_erase_supported"] == true && guarded_core.is_some(), egui::Button::selectable(self.tool == Tool::ProtectErase,"擦除用户保护（实验）")).clicked().then(|| self.tool=Tool::ProtectErase);
                    }
                    ui.add(egui::Slider::new(&mut self.radius,1..=64).text("半径 px"));ui.add(egui::Slider::new(&mut self.strength,1..=255).text("覆盖"));
                    if ui.button("撤销笔画").clicked() && !self.strokes.is_empty(){let mut next=self.strokes.clone();next.pop();self.save_draft_change(next);}
                    if ui.add_enabled(!self.strokes.is_empty(),egui::Button::new("丢弃本地草稿")).clicked(){self.save_draft_change(vec![]);}});
                ui.horizontal(|ui| {ui.label("显示已保存：");ui.selectable_value(&mut self.view,0,"叠图");ui.selectable_value(&mut self.view,1,"修改灰度");ui.selectable_value(&mut self.view,2,"保护灰度");});
                ui.small(format!("待保存笔画 {} / {}；增加修改遇到透明、保护或任务外像素时整次拒绝。",self.strokes.len(),MAX_OPS));
                if let Some(tex)=self.images.get(self.view).cloned() {
                    let crop=self.crop;
                    let ppp=ui.ctx().pixels_per_point().max(f32::MIN_POSITIVE);let size=vec2(self.crop[2] as f32/ppp,self.crop[3] as f32/ppp);
                    egui::ScrollArea::both().id_salt("mask-refine-scroll").scroll_source(egui::containers::scroll_area::ScrollSource {scroll_bar:true,drag:egui::containers::scroll_area::DragScroll::Never,mouse_wheel:true}).max_height(360.0).show(ui,|ui| {
                        let (alloc,response)=ui.allocate_exact_size(size+vec2(1.0/ppp,1.0/ppp),Sense::click_and_drag());
                        let min=pos2((alloc.min.x*ppp).ceil()/ppp,(alloc.min.y*ppp).ceil()/ppp);let dest=Rect::from_min_size(min,size);
                        self.controls["canvas"]=json!([dest.min.x,dest.min.y,dest.max.x,dest.max.y]);
                        ui.painter().image(tex.id(),dest,Rect::from_min_max(Pos2::ZERO,pos2(1.0,1.0)),Color32::WHITE);
                        let map=|p:Pos2| -> [u32;2] { [(((p.x-dest.min.x)*ppp).floor() as i64).clamp(0,crop[2] as i64-1) as u32,(((p.y-dest.min.y)*ppp).floor() as i64).clamp(0,crop[3] as i64-1) as u32] };
                        let events=ui.input(|i|i.events.clone());
                        let cancelled=self.active.as_ref().is_some_and(|s|s.tool!=self.tool || s.radius!=self.radius || s.strength!=self.strength)
                            || self.active_origin.is_some_and(|(origin,scale)|origin!=dest.min || scale!=ppp)
                            || events.iter().any(|e|matches!(e,egui::Event::MouseWheel{..}) || matches!(e,egui::Event::PointerButton{button,pressed:true,..} if *button!=egui::PointerButton::Primary));
                        if cancelled {self.active=None;self.active_origin=None;}
                        for event in events {match event {
                            egui::Event::PointerButton{pos,button:egui::PointerButton::Primary,pressed:true,..} if !cancelled && response.hovered() && dest.contains(pos) && self.strokes.len()<MAX_OPS => {self.active=Some(Stroke{tool:self.tool,points:vec![map(pos)],radius:self.radius,strength:self.strength});self.active_origin=Some((dest.min,ppp));},
                            egui::Event::PointerMoved(pos) => {if !dest.contains(pos) {self.active=None;self.active_origin=None;} else if let Some(stroke)=self.active.as_mut(){let p=map(pos);if stroke.points.last()!=Some(&p){stroke.points.push(p);}
                                if stroke.points.len()>MAX_STROKE_POINTS {self.active=None;self.active_origin=None;self.error=true;self.message="单笔过长，请分段绘制。".into();}}},
                            egui::Event::PointerButton{pos,button:egui::PointerButton::Primary,pressed:false,..} => {if let Some(mut stroke)=self.active.take() && dest.contains(pos){let p=map(pos);if stroke.points.last()!=Some(&p){stroke.points.push(p);}
                                if stroke_operation(&stroke,crop).is_ok(){let mut next=self.strokes.clone();next.push(stroke);self.save_draft_change(next);}else{self.error=true;self.message="单笔过长或没有有效覆盖，请分段绘制。".into();}}self.active_origin=None;},
                            egui::Event::PointerGone|egui::Event::WindowFocused(false) => {self.active=None;self.active_origin=None;},
                            _=>{}
                        }}
                        for stroke in self.strokes.iter().chain(self.active.iter()) {
                            let point=|p:&[u32;2]|dest.min+vec2((p[0] as f32+0.5)/ppp,(p[1] as f32+0.5)/ppp);
                            for pair in stroke.points.windows(2) {ui.painter().line_segment([point(&pair[0]),point(&pair[1])],egui::Stroke::new(stroke.radius as f32*2.0/ppp,stroke.tool.color()));}
                            for p in &stroke.points {ui.painter().circle_filled(point(p),stroke.radius as f32/ppp,stroke.tool.color());}
                        }
                    });
                }
            });
            let label=if self.journal.is_some(){"原样重试待恢复请求"}else{"另存新蒙版"};
            let button=ui.add_enabled(self.can_edit() && (self.journal.is_some() || !self.strokes.is_empty()),egui::Button::new(label));
            self.controls["submit"]=json!([button.rect.min.x,button.rect.min.y,button.rect.max.x,button.rect.max.y]);
            if button.clicked() && self.preflight_large_guard(settings, guarded_core) {
                    match self.submit(){Ok(q)=>request=Some(q),Err(e)=>{self.error=true;self.message=e;}}
            }
        });
        self.controls["header"] = json!([
            header.header_response.rect.min.x,
            header.header_response.rect.min.y,
            header.header_response.rect.max.x,
            header.header_response.rect.max.y
        ]);
        request
    }
}

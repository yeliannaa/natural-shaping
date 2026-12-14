//! A combined local starting point, never an automatic edit.
use egui::Ui;
use serde_json::{json, Value};
use super::s;
use std::sync::atomic::{AtomicU64,Ordering};
use std::time::{SystemTime,UNIX_EPOCH};
static IDS: AtomicU64 = AtomicU64::new(1);
fn new_id() -> String {
    let nanos=SystemTime::now().duration_since(UNIX_EPOCH).map_or(0,|d|d.as_nanos());
    format!("combo-{:x}-{nanos:x}-{:x}",std::process::id(),IDS.fetch_add(1,Ordering::Relaxed))
}

fn valid_bundle(p: &Value) -> bool {
    let recipe=&p["recipe"]; let tone=&p["parameters"];
    let controls = [("exposure",-1.5,1.5),("shadows",-1.0,1.0),("highlights",-1.0,1.0),("contrast",-1.0,1.0),("warmth",-1.0,1.0),("tint",-1.0,1.0),("saturation",-1.0,1.0)];
    matches!(s(recipe,"mode"),"natural"|"highp") && matches!(s(recipe,"scope"),"local"|"whole") && !s(recipe,"prompt").is_empty()
        && recipe["protect"].as_array().is_some_and(|a|a.iter().all(Value::is_string))
        && recipe["risks"].as_array().is_some_and(|a|a.iter().all(|v|!s(v,"id").is_empty()&&!s(v,"label").is_empty()))
        && recipe["feather"].as_f64().is_some_and(|n|(0.0..=256.0).contains(&n))
        && recipe["opacity"].as_f64().is_some_and(|n|(0.0..=1.0).contains(&n))
        && recipe["alignment"]["dx"].as_f64()==Some(0.0) && recipe["alignment"]["dy"].as_f64()==Some(0.0) && recipe["alignment"]["scale"].as_f64()==Some(1.0)
        && recipe["tone"]["enabled"].is_boolean() && recipe["tone"]["strength"].as_f64().is_some_and(|n|(0.0..=1.0).contains(&n)) && recipe["tone"]["max_shift"].as_f64().is_some_and(|n|(0.0..=32.0).contains(&n))
        && tone.as_object().is_some_and(|o|o.len()==controls.len()) && controls.iter().all(|(k,lo,hi)|tone[*k].as_f64().is_some_and(|n|(*lo..=*hi).contains(&n)))
        && p.get("delivery").is_none_or(|delivery| {
            delivery.as_object().is_some_and(|settings| settings.len() == 2)
                && matches!(s(delivery, "format"), "PNG" | "JPEG")
                && delivery["jpeg_quality"].as_u64().is_some_and(|quality| (65..=100).contains(&quality))
        })
}

/// Redact a single trusted-core favorite before it reaches any automation response.
pub(crate) fn favorite_starting_point(response:&Value,subject:&str,base:&str)->Option<Value> {
    let p=&response["result"]["preset"];
    if !matches!(subject,"portrait"|"figurine") || s(p,"subject_kind")!=subject || !valid_bundle(p) || base.is_empty() {return None;}
    let r=&p["recipe"];let tone=&r["tone"];
    let risks=r["risks"].as_array()?.iter().map(|risk|json!({"id":risk["id"],"label":risk["label"]})).collect::<Vec<_>>();
    Some(json!({"subject_kind":subject,"base_version":base,
        "task":{"mode":r["mode"],"scope":r["scope"],"prompt":r["prompt"],"protect":r["protect"],"risks":risks,
            "feather":r["feather"],"opacity":r["opacity"],"tone":{"enabled":tone["enabled"],"strength":tone["strength"],"max_shift":tone["max_shift"]}},
        "tone_parameters":p["parameters"],"interpretation":"user_favorite_starting_point_not_current_plan_or_authorization",
        "contains_current_selection_or_mask":false,"protection_is_instruction_only":true,"automatically_applies_edits":false}))
}

pub(crate) fn same_json(a:&Value,b:&Value) -> bool {
    match (a,b) {
        (Value::Number(_),Value::Number(_)) => a.as_f64()==b.as_f64(),
        (Value::Array(a),Value::Array(b)) => a.len()==b.len() && a.iter().zip(b).all(|(x,y)|same_json(x,y)),
        (Value::Object(a),Value::Object(b)) => a.len()==b.len() && a.iter().all(|(k,v)|b.get(k).is_some_and(|x|same_json(v,x))),
        _ => a==b,
    }
}
pub(crate) fn direct_management_response_matches(request:&Value,response:&Value) -> bool {
    let r=&response["result"];
    match s(request,"op") {
        "workflow_preset_favorite_save" => {
            let p=&r["preset"];
            p.as_object().is_some_and(|o|o.len()==6+usize::from(request.get("delivery").is_some()))
                && valid_bundle(p) && !s(p,"created_at").is_empty()
                && !s(request,"id").is_empty() && s(p,"id")==s(request,"id")
                && !s(request,"label").is_empty() && s(p,"label")==s(request,"label")
                && matches!(s(request,"subject_kind"),"portrait"|"figurine") && s(p,"subject_kind")==s(request,"subject_kind")
                && same_json(&p["recipe"],&request["recipe"])
                && same_json(&p["parameters"],&request["parameters"])
                && same_json(&p["delivery"],&request["delivery"])
        }
        "workflow_preset_favorite_delete" => !s(request,"id").is_empty() && matches!(s(request,"subject_kind"),"portrait"|"figurine") && s(r,"deleted_id")==s(request,"id")
            && s(r,"subject_kind")==s(request,"subject_kind"),
        _ => false,
    }
}

pub struct WorkflowPanel {
    project: String,
    base: String,
    subject: String,
    selected: String,
    task: String,
    tone: String,
    name: String,
    jpeg: bool,
    jpeg_quality: u32,
    bundles: Vec<Value>,
    direct_ids: Vec<String>,
    tasks: Vec<Value>,
    tones: Vec<Value>,
    pending: Option<(String, String, String, String)>,
    // A deliberately loaded preset or explicitly shared draft, bound to its current scope.
    model_snapshot: Option<(String, String, String, String, Value, Value, bool)>,
    model_source: Option<(String,String)>,
    model_favorite_subject: Option<String>,
    message: String,
    #[cfg(test)]
    controls: Value,
}
impl Default for WorkflowPanel {
    fn default() -> Self {
        Self {project:String::new(),base:String::new(),subject:"portrait".into(), selected:String::new(),task:String::new(),tone:String::new(),name:String::new(),jpeg:false,jpeg_quality:94,bundles:vec![],direct_ids:vec![],tasks:vec![],tones:vec![],pending:None,model_snapshot:None,model_source:None,model_favorite_subject:None,message:String::new(), #[cfg(test)] controls:json!({})}
    }
}
impl WorkflowPanel {
    fn delivery_settings(&self) -> Value {
        json!({"format": if self.jpeg { "JPEG" } else { "PNG" }, "jpeg_quality": self.jpeg_quality})
    }

    fn load_delivery_settings(&mut self, preset: &Value) {
        self.jpeg = preset["delivery"]["format"] == "JPEG";
        self.jpeg_quality = preset["delivery"]["jpeg_quality"].as_u64().unwrap_or(94) as u32;
    }

    #[cfg(test)]
    pub(crate) fn test_pending(&mut self, project: &str, base: &str, subject: &str, id: &str) {
        self.sync(project,base); self.subject=subject.into();self.selected=id.into();
        self.pending=Some((project.into(),base.into(),subject.into(),id.into()));
    }
    #[cfg(test)]
    pub(crate) fn test_favorite_pending(&mut self, project: &str, base: &str, subject: &str) {
        self.sync(project,base); self.set_subject(subject);self.selected.clear();
        self.pending=Some((project.into(),base.into(),subject.into(),String::new()));
    }
    #[cfg(test)]
    pub(crate) fn test_subject(&mut self, subject:&str) { self.set_subject(subject); }
    #[cfg(test)]
    pub(crate) fn test_message(&self) -> &str { &self.message }
    pub fn sync(&mut self, project: &str, base: &str) {
        if self.project != project || self.base != base {
            self.project = project.into(); self.base = base.into(); self.pending = None; self.model_snapshot = None; self.model_source=None;
        }
    }
    pub(crate) fn sync_model_source(&mut self,source:Option<(String,String)>) {
        if self.model_source!=source {self.model_snapshot=None;self.model_source=source;}
    }
    pub(crate) fn model_favorite_subject(&self)->Option<&str> {self.model_favorite_subject.as_deref()}
    #[cfg(test)]
    pub(crate) fn test_confirm_model_favorite_subject(&mut self,subject:&str) {self.model_favorite_subject=Some(subject.into());}
    /// Capture only after the user-loaded bundle passed all validation and reached both panels.
    pub(crate) fn capture_model_snapshot(&mut self, quality: Value, fast: &Value) {
        if self.model_source.is_some() && !self.project.is_empty() && !self.base.is_empty() && !self.selected.is_empty()
            && s(&quality,"subject_kind") == self.subject && s(fast,"project") == self.project
            && s(fast,"expected_version") == self.base && s(fast,"kind") == "tone" && s(fast,"subject_kind") == self.subject {
            self.model_snapshot=Some((self.project.clone(),self.base.clone(),self.subject.clone(),self.selected.clone(),quality,fast["adjustments"].clone(),false));
        } else { self.model_snapshot=None; }
    }
    fn draft_share_ready(&self, scope_ready: bool, quality: &Value, fast: &Value) -> bool {
        let subject=s(quality,"subject_kind");
        let mut recipe=quality["recipe"].clone();
        // Alignment is specific to the photo and is never part of the shared payload.
        if !recipe.is_object() { return false; }
        recipe["alignment"]=json!({"dx":0,"dy":0,"scale":1});
        scope_ready && self.model_source.is_some() && !self.project.is_empty() && !self.base.is_empty() && !s(&recipe,"prompt").trim().is_empty()
            && matches!(subject,"portrait"|"figurine") && s(fast,"subject_kind")==subject
            && s(fast,"project")==self.project && s(fast,"expected_version")==self.base && s(fast,"kind")=="tone"
            && valid_bundle(&json!({"recipe":recipe,"parameters":fast["adjustments"]}))
    }
    fn share_current_draft(&mut self, scope_ready: bool, quality: &Value, fast: &Value) -> bool {
        if !self.draft_share_ready(scope_ready,quality,fast) { return false; }
        self.set_subject(s(quality,"subject_kind"));
        self.model_snapshot=Some((self.project.clone(),self.base.clone(),self.subject.clone(),self.selected.clone(),quality.clone(),fast["adjustments"].clone(),true));
        true
    }
    /// Do not expose saved libraries or other drafts. A changed selection, scope, or parameter
    /// makes the snapshot unavailable until explicitly shared or loaded again.
    pub(crate) fn selected_for_model(&mut self, project: &str, base: &str, quality: &Value, fast: &Value) -> Value {
        let Some((p,b,subject,id,original,tone,is_draft))=&self.model_snapshot else {return Value::Null;};
        if project.is_empty() || base.is_empty() || p != project || b != base
            || p != &self.project || b != &self.base || subject != &self.subject || id != &self.selected
            || quality != original || s(fast,"project") != project || s(fast,"expected_version") != base
            || s(fast,"kind") != "tone" || s(fast,"subject_kind") != subject || &fast["adjustments"] != tone {self.model_snapshot=None;return Value::Null;}
        let task=&original["recipe"];
        let interpretation=if *is_draft {"user_shared_current_draft_not_confirmed_plan_or_authorization"} else {"user_selected_preset_starting_point_not_current_plan_or_authorization"};
        json!({"base_version":base,"subject_kind":subject,"task":{"mode":task["mode"],"scope":task["scope"],"prompt":task["prompt"],"protect":task["protect"],"risks":task["risks"],"feather":task["feather"],"opacity":task["opacity"],"tone":task["tone"]},"tone_parameters":tone,"interpretation":interpretation,"contains_current_selection_or_mask":false,"protection_is_instruction_only":true,"automatically_applies_edits":false})
    }
    pub fn aborted(&mut self) { self.pending = None; }
    pub(crate) fn discard_model_snapshot(&mut self) { self.model_snapshot = None; }
    fn request(&self, op: &str) -> Value {
        let root = super::settings_path().parent().unwrap_or_else(|| std::path::Path::new(".")).join("personal-presets");
        json!({"op":op,"project":self.project,"expected_version":self.base,"library_root":root,"subject_kind":self.subject})
    }
    fn set_subject(&mut self, subject: &str) {
        if self.subject != subject {
            self.subject=subject.into();self.bundles.clear();self.direct_ids.clear();self.tasks.clear();self.tones.clear();self.selected.clear();self.task.clear();self.tone.clear();self.pending=None;self.model_snapshot=None;
        }
    }
    pub fn ui(&mut self, ui: &mut Ui, busy: bool, scope_ready: bool, quality: &Value, fast: &Value) -> Option<Value> {
        #[cfg(test)] {let r=ui.clip_rect();self.controls["outer_clip"]=json!([r.min.x,r.min.y,r.max.x,r.max.y]);}
        let mut q = None;
        ui.horizontal_wrapped(|ui| {
            ui.label("常用起点：");
            for (subject,label) in [("portrait","载入常用真人／Cos"),("figurine","载入常用手办")] {
                let button=ui.add_enabled(!busy && !self.project.is_empty() && !self.base.is_empty(),egui::Button::new(label));
                #[cfg(test)] {self.controls[format!("favorite_{subject}")]=json!([button.rect.min.x,button.rect.min.y,button.rect.max.x,button.rect.max.y]);}
                if button.clicked() {
                    self.model_favorite_subject=Some(subject.into());
                    self.set_subject(subject); self.selected.clear(); self.model_snapshot=None;
                    self.pending=Some((self.project.clone(),self.base.clone(),self.subject.clone(),String::new()));
                    q=Some(self.request("workflow_preset_favorite_load"));
                }
            }
        });
        ui.small("载入时会向本项目已获读取授权的模型共享所选任务文字和光色，自由填写的文字也会共享；微调后需重新共享。");
        ui.small("已获项目读取授权的模型可读取本会话类别的常用起点；保护文字不是蒙版，共享不会自动修改照片。");
        ui.small(match self.model_favorite_subject.as_deref() {Some("portrait")=>"本会话明确选择：真人／Cos（后续项目沿用，可切换）",Some("figurine")=>"本会话明确选择：手办（后续项目沿用，可切换）",_=>"本会话尚未明确选择主体类别；默认显示不算选择。"});
        let share=ui.add_enabled(!busy && self.draft_share_ready(scope_ready,quality,fast),egui::Button::new("共享当前草稿给模型"));
        #[cfg(test)] {self.controls["share_draft"]=json!([share.rect.min.x,share.rect.min.y,share.rect.max.x,share.rect.max.y]);}
        if share.clicked() && self.share_current_draft(scope_ready,quality,fast) {
            self.message.clear();
        }
        if let Some(snapshot)=self.model_snapshot.as_ref() {
            ui.small(if snapshot.6 {"当前任务文字与光色草稿已共享；不是已确认方案或修改授权。"} else {"载入的任务文字与光色已共享；不是已确认方案或修改授权。"});
        }
        let task_description_ready = !s(&quality["recipe"], "prompt").trim().is_empty();
        ui.horizontal_wrapped(|ui| {
            ui.label("保存当前起点名称");ui.text_edit_singleline(&mut self.name);
            for (subject,label) in [("portrait","保存为常用真人／Cos"),("figurine","保存为常用手办")] {
                let ready=!busy && task_description_ready && !self.name.trim().is_empty() && !self.project.is_empty() && !self.base.is_empty()
                    && s(quality,"subject_kind")==subject && s(fast,"subject_kind")==subject
                    && s(fast,"project")==self.project && s(fast,"expected_version")==self.base && s(fast,"kind")=="tone";
                let b=ui.add_enabled(ready,egui::Button::new(label));
                #[cfg(test)] {self.controls[format!("favorite_save_{subject}")]=json!([b.rect.min.x,b.rect.min.y,b.rect.max.x,b.rect.max.y]);}
                if b.clicked() {
                    self.model_favorite_subject=Some(subject.into());
                    self.set_subject(subject);
                    self.message.clear();
                    let mut recipe=quality["recipe"].clone();recipe["alignment"]=json!({"dx":0,"dy":0,"scale":1});
                    recipe["prompt"]=json!(s(&recipe,"prompt").trim());
                    let mut r=self.request("workflow_preset_favorite_save");r["subject_kind"]=json!(subject);
                    r["id"]=json!(new_id());r["label"]=json!(self.name.trim());r["recipe"]=recipe;r["parameters"]=fast["adjustments"].clone();
                    r["delivery"]=self.delivery_settings();q=Some(r);
                }
            }
        });
        ui.horizontal(|ui| {
            ui.label("预设修图导出");
            ui.radio_value(&mut self.jpeg, false, "PNG");
            ui.radio_value(&mut self.jpeg, true, "JPEG");
            if self.jpeg {
                ui.add(egui::DragValue::new(&mut self.jpeg_quality).range(65..=100).prefix("画质 "));
            }
        });
        if !self.name.trim().is_empty() && !task_description_ready {
            ui.small("请先在下方“4 · 基础精修配方”中填写“精修目标与模型提示词”。");
        }
        ui.small("保存前请让任务与快速调参的主体一致；不保存旧图位置、蒙版或位移。");
        let help = egui::CollapsingHeader::new("预设与共享说明").id_salt("workflow-preset-help").show(ui, |ui| {
            ui.small("明确选择的真人／手办类别作为本会话类别，可供获当前项目读取授权的模型读取该类别已设常用的一份起点；自由任务文字会共享。此类别会沿用到本会话后续项目，换类别请本人重新选择；默认显示不算选择。");
            ui.small("仅在项目身份、当前母版和快速调参草稿来源可核验且一致时共享；请在来源变化后重新载入或准备当前图草稿。");
            ui.small("获本项目读取授权的自动化可读取共享的任务文字和光色。再次修改后需重新共享；保护文字不是蒙版，不自动修改照片。请填写任务描述，让任务与光色调参的主体一致。");
            ui.small("直接保存当前任务草稿和七项光色，不需要先保存组件；先将任务与快速调参的主体均切换到所选类别，并选择光色调参。不会保存旧图位置、蒙版或位移。");
            ui.small("直接保存使用新版本独立索引；共享库中旧版本仍显示旧常用设置，两者不会自动同步。");
        });
        #[cfg(test)] {self.controls["help_header"]=json!([help.header_response.rect.min.x,help.header_response.rect.min.y,help.header_response.rect.max.x,help.header_response.rect.max.y]);}
        #[cfg(not(test))] let _ = help;
        let shown = egui::CollapsingHeader::new("组合预设（任务 + 光色）").id_salt("workflow-preset").show(ui, |ui| {
            ui.small("载入组合时向本项目已获读取授权的模型共享所选任务文字和光色，自由填写的文字也会共享；微调后需重新共享。不会共享个人预设列表，不修改照片，不带旧蒙版或坐标。保护文字不会自动变成蒙版。");
            let old = self.subject.clone();
            ui.horizontal(|ui| {for (subject,label) in [("portrait","真人／Cos"),("figurine","手办")] {let b=ui.selectable_value(&mut self.subject,subject.into(),label);#[cfg(test)] {let r=b.rect;self.controls[format!("model_subject_{subject}")]=json!([r.min.x,r.min.y,r.max.x,r.max.y]);} if b.clicked(){self.model_favorite_subject=Some(subject.into());}}});
            if old != self.subject { let selected=self.subject.clone();self.subject=old;self.set_subject(&selected); }
            if self.subject == "figurine" {ui.small("手办仅用于构图、氛围和调色，保留造型与涂装；分类不会自动识别内容。");}
            if ui.add_enabled(!busy, egui::Button::new("读取组合与组件")).clicked() { q=Some(self.request("workflow_preset_list")); }
            ui.horizontal_wrapped(|ui| {
                egui::ComboBox::from_id_salt("workflow-select").selected_text(self.bundles.iter().find(|p|s(p,"id")==self.selected).map_or("选择组合",|p|s(p,"label"))).show_ui(ui,|ui|{for p in &self.bundles {ui.selectable_value(&mut self.selected,s(p,"id").into(),s(p,"label"));}});
                let load=ui.add_enabled(!busy && !self.selected.is_empty() && !self.project.is_empty() && !self.base.is_empty(),egui::Button::new("载入组合"));
                #[cfg(test)] {self.controls["load"]=json!([load.rect.min.x,load.rect.min.y,load.rect.max.x,load.rect.max.y]);}
                if load.clicked() {
                    let mut r=self.request("workflow_preset_load");r["id"]=json!(self.selected);
                    self.pending=Some((self.project.clone(),self.base.clone(),self.subject.clone(),self.selected.clone()));q=Some(r);
                }
                if ui.add_enabled(!busy && !self.selected.is_empty() && self.bundles.iter().any(|p|s(p,"id")==self.selected),egui::Button::new("设为当前类别常用")).clicked() {
                    self.model_favorite_subject=Some(self.subject.clone());
                    let mut r=self.request("workflow_preset_favorite_set");r["id"]=json!(self.selected);q=Some(r);
                }
                if ui.add_enabled(!busy,egui::Button::new("清除当前类别常用")).clicked() {
                    let mut r=self.request("workflow_preset_favorite_set");r["id"]=Value::Null;q=Some(r);
                }
                let chosen=self.bundles.iter().find(|p|s(p,"id")==self.selected && self.direct_ids.iter().any(|id|id==&self.selected)).cloned();
                let delete=ui.add_enabled(!busy && chosen.is_some(),egui::Button::new("删除所选直接保存的组合"));
                #[cfg(test)] {self.controls["delete_direct"]=json!([delete.rect.min.x,delete.rect.min.y,delete.rect.max.x,delete.rect.max.y]);}
                if delete.clicked() && let Some(expected) = chosen {
                    let mut r = self.request("workflow_preset_favorite_delete");
                    r["id"] = json!(self.selected);
                    r["expected"] = expected;
                    q = Some(r);
                }
            });
            ui.small("仅删除明确选中的直接保存组合；如果它是常用项会解除常用，当前草稿和照片不变。");
            ui.small("组合新的起点：先分别保存任务配方和光色预设，再选择两者。它们各自仍可单独使用。");
            ui.horizontal_wrapped(|ui|{
                egui::ComboBox::from_id_salt("workflow-task").selected_text(self.tasks.iter().find(|p|s(p,"id")==self.task).map_or("选择任务",|p|s(p,"label"))).show_ui(ui,|ui|{for p in &self.tasks {ui.selectable_value(&mut self.task,s(p,"id").into(),s(p,"label"));}});
                egui::ComboBox::from_id_salt("workflow-tone").selected_text(self.tones.iter().find(|p|s(p,"id")==self.tone).map_or("选择光色",|p|s(p,"label"))).show_ui(ui,|ui|{for p in &self.tones {ui.selectable_value(&mut self.tone,s(p,"id").into(),s(p,"label"));}});
            });
            ui.horizontal_wrapped(|ui|{
                ui.label("名称");ui.text_edit_singleline(&mut self.name);
                if ui.add_enabled(!busy && !self.name.trim().is_empty() && !self.task.is_empty() && !self.tone.is_empty(),egui::Button::new("保存组合")).clicked() {
                    let mut r=self.request("workflow_preset_save");r["id"]=json!(new_id());r["label"]=json!(self.name.trim());r["task_id"]=json!(self.task);r["tone_id"]=json!(self.tone);
                    r["delivery"]=self.delivery_settings();q=Some(r);
                }
            });
        });
        if !self.message.is_empty(){ui.label(&self.message);}
        #[cfg(test)] {self.controls["header"]=json!([shown.header_response.rect.min.x,shown.header_response.rect.min.y,shown.header_response.rect.max.x,shown.header_response.rect.max.y]);}
        #[cfg(not(test))] let _ = shown;
        q
    }
    pub fn completed(&mut self, op:&str, response:&Value) -> Option<Value> {
        let r=&response["result"];
        match op {
            "workflow_preset_list" if s(r,"subject_kind")==self.subject => {
                self.bundles=r["presets"].as_array().cloned().unwrap_or_default();self.direct_ids=r["direct_ids"].as_array().map(|a|a.iter().filter_map(Value::as_str).map(str::to_owned).collect()).unwrap_or_default();self.tasks=r["task_choices"].as_array().cloned().unwrap_or_default();self.tones=r["tone_choices"].as_array().cloned().unwrap_or_default();self.message="已读取当前类别的组合与组件。".into();None
            }
            "workflow_preset_save" => {
                let p=&r["preset"];
                if s(p,"subject_kind")==self.subject && !s(p,"id").is_empty() && valid_bundle(p) {
                    self.selected=s(p,"id").into();self.bundles.push(p.clone());
                    self.message="已保存快照，可直接载入或在其他项目读取。".into();
                } else {self.message="已保存，但当前类别已变化；请重新读取组合。".into();}
                None
            }
            "workflow_preset_favorite_set" => {
                self.message=if s(r,"subject_kind")!=self.subject {"操作已完成；类别已切换，请查看对应类别。"}
                    else if r["set"]==true {"已设置此类别的常用组合；新项目可直接载入。"} else {"已清除此类别的常用组合。"}.into();None
            }
            "workflow_preset_favorite_save" => {
                let p=&r["preset"];
                if s(p,"subject_kind")==self.subject && !s(p,"id").is_empty() && valid_bundle(p) {
                    self.bundles.push(p.clone());self.direct_ids.push(s(p,"id").into());self.message="已保存为当前类别常用组合；未修改照片。".into();
                } else {self.message="常用组合已保存；类别已切换，请读取对应类别。".into();}
                None
            }
            "workflow_preset_favorite_delete" => {
                let id=s(r,"deleted_id");
                if s(r,"subject_kind")==self.subject && !id.is_empty() {
                    self.bundles.retain(|p|s(p,"id")!=id);self.direct_ids.retain(|entry|entry!=id);
                    if self.selected==id {self.selected.clear();self.model_snapshot=None;}
                }
                self.message="所选组合已删除；当前草稿及照片不变。".into();None
            }
            "workflow_preset_favorite_load" => {
                let expected=self.pending.take()?;let p=&r["preset"];
                if expected != (self.project.clone(),self.base.clone(),self.subject.clone(),self.selected.clone()) || !expected.3.is_empty() || s(p,"id").is_empty() || s(p,"subject_kind") != expected.2 || !valid_bundle(p) {self.message="常用组合与当前项目或类别不一致，请重新载入。".into();return None;}
                self.load_delivery_settings(p);
                self.selected=s(p,"id").into();self.message="已载入常用任务及光色参数，可继续调整；尚未修改照片。".into();Some(p.clone())
            }
            "workflow_preset_load" => {
                let expected=self.pending.take()?;let p=&r["preset"];
                if expected != (self.project.clone(),self.base.clone(),self.subject.clone(),self.selected.clone()) || s(p,"id") != expected.3 || s(p,"subject_kind") != expected.2 || !valid_bundle(p) {self.message="组合与当前项目或选择不一致，请重新载入。".into();return None;}
                self.load_delivery_settings(p);
                self.message="已载入任务及光色参数，可分别微调；尚未修改照片。".into();Some(p.clone())
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn example() -> Value {
        json!({"id":"set1","subject_kind":"portrait","recipe":{"mode":"natural","scope":"local","prompt":"局部调整","protect":["妆容"],"risks":[{"id":"edge","label":"边缘"}],"feather":3.0,"opacity":0.8,"alignment":{"dx":0,"dy":0,"scale":1},"tone":{"enabled":false,"strength":0.5,"max_shift":16}},"parameters":{"exposure":0.4,"shadows":0.0,"highlights":0.0,"contrast":0.0,"warmth":0.0,"tint":0.0,"saturation":0.0}})
    }
    fn panel() -> WorkflowPanel {
        let mut p=WorkflowPanel::default();p.sync("project", "v1");p.sync_model_source(Some(("test-project".into(),"test-sha".into())));p.selected="set1".into();p.pending=Some(("project".into(),"v1".into(),"portrait".into(),"set1".into()));p
    }
    fn frame(ctx:&egui::Context,p:&mut WorkflowPanel,events:Vec<egui::Event>)->Option<Value>{
        let quality=json!({"subject_kind":"portrait","recipe":example()["recipe"]});
        let fast=json!({"subject_kind":"portrait","project":p.project,"expected_version":p.base,"kind":"tone","adjustments":example()["parameters"]});
        frame_drafts(ctx,p,events,&quality,&fast)
    }
    fn frame_drafts(ctx:&egui::Context,p:&mut WorkflowPanel,events:Vec<egui::Event>,quality:&Value,fast:&Value)->Option<Value>{
        let mut request=None;
        let input=egui::RawInput{screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(900.0,800.0))),events,..Default::default()};
        let mut output=ctx.run_ui(input,|ui|{request=p.ui(ui,false,true,quality,fast);});
        output.textures_delta.clear();
        request
    }
    fn point(p:&WorkflowPanel,key:&str)->egui::Pos2 {let a=p.controls[key].as_array().expect("control");egui::pos2(((a[0].as_f64().unwrap()+a[2].as_f64().unwrap())/2.0) as f32,((a[1].as_f64().unwrap()+a[3].as_f64().unwrap())/2.0) as f32)}
    fn mouse(pos:egui::Pos2,pressed:bool)->egui::Event {egui::Event::PointerButton{pos,button:egui::PointerButton::Primary,pressed,modifiers:egui::Modifiers::NONE}}
    #[test]
    fn compact_preset_panel_keeps_common_actions_and_details_reachable() {
        fn collect(shape:&egui::Shape,out:&mut Vec<String>) {
            match shape {egui::Shape::Text(t)=>out.push(t.galley.job.text.clone()),egui::Shape::Vec(v)=>for s in v {collect(s,out)},_=>{}}
        }
        for width in [320.0, 1200.0] {
            let ctx=egui::Context::default();ctx.global_style_mut(|style|style.animation_time=0.0);let mut p=panel();p.pending=None;
            let quality=json!({"subject_kind":"portrait","recipe":example()["recipe"]});
            let fast=json!({"subject_kind":"portrait","project":"project","expected_version":"v1","kind":"tone","adjustments":example()["parameters"]});
            let render=|p:&mut WorkflowPanel,events:Vec<egui::Event>,height:f32| {
                let input=egui::RawInput{screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(width,height))),events,..Default::default()};
                let mut output=ctx.run_ui(input,|ui|{egui::ScrollArea::vertical().id_salt("compact-workflow-test").show(ui,|ui|{p.ui(ui,false,true,&quality,&fast);});});
                let mut texts=Vec::new();for clipped in &output.shapes {collect(&clipped.shape,&mut texts);}
                output.textures_delta.clear();texts
            };
            let texts=render(&mut p,vec![],800.0);
            assert!(texts.iter().any(|t|t.contains("自由填写的文字也会共享")),"{width}: {texts:?}");
            assert!(texts.iter().any(|t|t.contains("本会话类别的常用起点") && t.contains("保护文字不是蒙版")),"{width}: {texts:?}");
            assert!(texts.iter().any(|t|t.contains("默认显示不算选择")),"{width}: {texts:?}");
            assert!(!texts.iter().any(|t|t.contains("共享库中旧版本仍显示旧常用设置")),"details should initially be collapsed");
            let clip=p.controls["outer_clip"].as_array().unwrap();
            let left=clip[0].as_f64().unwrap();let right=clip[2].as_f64().unwrap();
            for key in ["favorite_portrait","favorite_figurine","share_draft","favorite_save_portrait","favorite_save_figurine","help_header","header"] {
                let r=p.controls[key].as_array().expect("visible control");
                assert!(r[0].as_f64().unwrap()>=left && r[2].as_f64().unwrap()<=right && r[3].as_f64().unwrap()<800.0,"{width} {key}: {r:?}, clip {clip:?}");
            }
            if width==1200.0 {
                let y=p.controls["header"][3].as_f64().unwrap();
                assert!(y<260.0,"common actions occupy too much height: {y}");
            }
            let help=point(&p,"help_header");
            render(&mut p,vec![egui::Event::PointerMoved(help),mouse(help,true)],800.0);
            render(&mut p,vec![mouse(help,false)],800.0);
            let texts=render(&mut p,vec![],2400.0);
            assert!(texts.iter().any(|t|t.contains("共享库中旧版本仍显示旧常用设置")),"{width}: {texts:?}");
            assert!(texts.iter().any(|t|t.contains("仅在项目身份、当前母版和快速调参草稿来源可核验")),"{width}: {texts:?}");
        }
    }
    #[test]
    fn favorite_model_subject_requires_actual_explicit_ui_choice() {
        let ctx=egui::Context::default();let mut p=panel();assert!(p.model_favorite_subject().is_none());
        frame(&ctx,&mut p,vec![]);let header=point(&p,"header");
        frame(&ctx,&mut p,vec![egui::Event::PointerMoved(header),mouse(header,true)]);frame(&ctx,&mut p,vec![mouse(header,false)]);frame(&ctx,&mut p,vec![]);
        let portrait=point(&p,"model_subject_portrait");frame(&ctx,&mut p,vec![egui::Event::PointerMoved(portrait),mouse(portrait,true)]);frame(&ctx,&mut p,vec![mouse(portrait,false)]);
        assert_eq!(p.model_favorite_subject(),Some("portrait"));p.sync("next-project","v2");assert_eq!(p.model_favorite_subject(),Some("portrait"));
        frame(&ctx,&mut p,vec![]);let figurine=point(&p,"model_subject_figurine");frame(&ctx,&mut p,vec![egui::Event::PointerMoved(figurine),mouse(figurine,true)]);frame(&ctx,&mut p,vec![mouse(figurine,false)]);
        assert_eq!(p.model_favorite_subject(),Some("figurine"));
    }
    #[test]
    fn load_buttons_disclose_automatic_sharing_and_free_text_in_rendered_ui() {
        fn collect(shape:&egui::Shape,out:&mut Vec<String>) {
            match shape { egui::Shape::Text(t)=>out.push(t.galley.job.text.clone()),egui::Shape::Vec(v)=>for s in v {collect(s,out)},_=>{} }
        }
        let ctx=egui::Context::default();let mut p=panel();p.pending=None;
        let quality=json!({"subject_kind":"portrait","recipe":example()["recipe"]});
        let fast=json!({"subject_kind":"portrait","project":"project","expected_version":"v1","kind":"tone","adjustments":example()["parameters"]});
        p.capture_model_snapshot(quality.clone(),&fast);
        frame_drafts(&ctx,&mut p,vec![],&quality,&fast);let header=point(&p,"header");
        frame_drafts(&ctx,&mut p,vec![egui::Event::PointerMoved(header),mouse(header,true)],&quality,&fast);
        frame_drafts(&ctx,&mut p,vec![mouse(header,false)],&quality,&fast);
        frame_drafts(&ctx,&mut p,vec![],&quality,&fast);
        let input=egui::RawInput{screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(1200.0,1600.0))),..Default::default()};
        let output=ctx.run_ui(input,|ui|{p.ui(ui,false,true,&quality,&fast);});
        let mut texts=Vec::new();for clipped in &output.shapes {collect(&clipped.shape,&mut texts);}
        assert!(texts.iter().any(|t|t.contains("载入时会向") && t.contains("自由填写的文字也会共享") && t.contains("微调后需重新共享")),"{texts:?}");
        assert!(texts.iter().any(|t|t.contains("载入组合时") && t.contains("自由填写的文字也会共享") && t.contains("微调后需重新共享")),"{texts:?}");
        assert!(texts.iter().any(|t|t.contains("载入的任务文字与光色已共享") && t.contains("不是已确认方案或修改授权")),"{texts:?}");
    }
    #[test]
    fn direct_favorite_save_requires_nonblank_task_and_explains_where_to_fill_it() {
        fn collect(shape:&egui::Shape,out:&mut Vec<String>) {
            match shape {egui::Shape::Text(t)=>out.push(t.galley.job.text.clone()),egui::Shape::Vec(v)=>for s in v {collect(s,out)},_=>{}}
        }
        for subject in ["portrait","figurine"] {
            let ctx=egui::Context::default();let mut p=WorkflowPanel::default();p.sync("project","v1");p.name="我的起点".into();
            let mut quality=json!({"subject_kind":subject,"recipe":example()["recipe"]});
            let fast=json!({"subject_kind":subject,"project":"project","expected_version":"v1","kind":"tone","adjustments":example()["parameters"]});
            let frame=|p:&mut WorkflowPanel,quality:&Value,busy:bool,events:Vec<egui::Event>| {
                let input=egui::RawInput{screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(1200.0,1600.0))),events,..Default::default()};
                let mut request=None;let mut out=ctx.run_ui(input,|ui|request=p.ui(ui,busy,true,quality,&fast));
                let mut texts=Vec::new();for shape in &out.shapes {collect(&shape.shape,&mut texts);}out.textures_delta.clear();(request,texts)
            };
            for prompt in ["", "  \t\n　"] {
                quality["recipe"]["prompt"]=json!(prompt);
                let (_,texts)=frame(&mut p,&quality,false,vec![]);
                assert!(texts.iter().any(|s|s.contains("4 · 基础精修配方") && s.contains("精修目标与模型提示词")));
                let pos=point(&p,&format!("favorite_save_{subject}"));
                assert!(frame(&mut p,&quality,false,vec![egui::Event::PointerMoved(pos),mouse(pos,true)]).0.is_none());
                assert!(frame(&mut p,&quality,false,vec![mouse(pos,false)]).0.is_none());
                assert_eq!(p.name,"我的起点");assert_eq!(quality["recipe"]["prompt"],prompt);
            }
            quality["recipe"]["prompt"]=json!("  保留造型，调整光色  ");
            frame(&mut p,&quality,true,vec![]);let pos=point(&p,&format!("favorite_save_{subject}"));
            frame(&mut p,&quality,true,vec![egui::Event::PointerMoved(pos),mouse(pos,true)]);
            assert!(frame(&mut p,&quality,true,vec![mouse(pos,false)]).0.is_none());
            frame(&mut p,&quality,false,vec![]);let pos=point(&p,&format!("favorite_save_{subject}"));
            frame(&mut p,&quality,false,vec![egui::Event::PointerMoved(pos),mouse(pos,true)]);
            let q=frame(&mut p,&quality,false,vec![mouse(pos,false)]).0.expect("valid task should save");
            assert_eq!(q["op"],"workflow_preset_favorite_save");assert_eq!(q["subject_kind"],subject);
            assert_eq!(q["recipe"]["prompt"],"保留造型，调整光色");
        }
    }
    #[test]
    fn direct_favorite_save_button_uses_only_current_matching_drafts() {
        let ctx=egui::Context::default();let mut p=WorkflowPanel::default();p.sync("project","v1");p.name="当前起点".into();
        let mut recipe=example()["recipe"].clone();recipe["alignment"]=json!({"dx":12,"dy":3,"scale":1.1});
        let quality=json!({"subject_kind":"portrait","recipe":recipe});
        let mut fast=json!({"subject_kind":"portrait","project":"project","expected_version":"v1","kind":"tone","adjustments":example()["parameters"],"crop_rect":[10,20,30,40],"mask_id":"private-mask"});
        frame_drafts(&ctx,&mut p,vec![],&quality,&fast);
        let figurine=point(&p,"favorite_save_figurine");
        frame_drafts(&ctx,&mut p,vec![egui::Event::PointerMoved(figurine),mouse(figurine,true)],&quality,&fast);
        assert!(frame_drafts(&ctx,&mut p,vec![mouse(figurine,false)],&quality,&fast).is_none());
        let portrait=point(&p,"favorite_save_portrait");
        frame_drafts(&ctx,&mut p,vec![egui::Event::PointerMoved(portrait),mouse(portrait,true)],&quality,&fast);
        let request=frame_drafts(&ctx,&mut p,vec![mouse(portrait,false)],&quality,&fast).expect("explicit save");
        assert_eq!(request["op"],"workflow_preset_favorite_save");assert_eq!(request["subject_kind"],"portrait");
        assert_eq!(request["recipe"]["alignment"],json!({"dx":0,"dy":0,"scale":1}));
        assert_eq!(request["parameters"]["exposure"],0.4);
        assert!(!request.to_string().contains("private-mask"));assert!(request.get("crop_rect").is_none());
        fast["expected_version"]=json!("other");
        frame_drafts(&ctx,&mut p,vec![egui::Event::PointerMoved(portrait),mouse(portrait,true)],&quality,&fast);
        assert!(frame_drafts(&ctx,&mut p,vec![mouse(portrait,false)],&quality,&fast).is_none());
        let mut figure_quality=quality.clone();figure_quality["subject_kind"]=json!("figurine");
        fast["subject_kind"]=json!("figurine");fast["expected_version"]=json!("v1");
        frame_drafts(&ctx,&mut p,vec![],&figure_quality,&fast);let figurine=point(&p,"favorite_save_figurine");
        frame_drafts(&ctx,&mut p,vec![egui::Event::PointerMoved(figurine),mouse(figurine,true)],&figure_quality,&fast);
        let figure=frame_drafts(&ctx,&mut p,vec![mouse(figurine,false)],&figure_quality,&fast).expect("explicit figurine save");
        assert_eq!(figure["subject_kind"],"figurine");assert_eq!(figure["recipe"]["alignment"],json!({"dx":0,"dy":0,"scale":1}));
    }
    #[test]
    fn direct_save_response_binding_accepts_real_core_normalization_and_rejects_mismatch() {
        let fixture:Value=serde_json::from_str(include_str!("../tests/fixtures/workflow-direct-real-core.json")).unwrap();
        let request=&fixture["request"];let mut response=fixture["response"].clone();
        assert!(direct_management_response_matches(request,&response));
        response["result"]["preset"]["parameters"]["exposure"]=json!(0.5);
        assert!(!direct_management_response_matches(request,&response));
    }
    #[test]
    fn favorite_buttons_request_explicit_category_without_listing_library() {
        for (subject,project,base) in [("portrait","project-a","a1"),("figurine","project-b","b1")] {
            let ctx=egui::Context::default();let mut p=WorkflowPanel::default();p.sync(project,base);
            frame(&ctx,&mut p,vec![]);let button=point(&p,&format!("favorite_{subject}"));
            frame(&ctx,&mut p,vec![egui::Event::PointerMoved(button),mouse(button,true)]);
            let q=frame(&ctx,&mut p,vec![mouse(button,false)]).expect("favorite load from one button");
            assert_eq!(q["op"],"workflow_preset_favorite_load");assert_eq!(q["subject_kind"],subject);
            assert_eq!(q["project"],project);assert_eq!(q["expected_version"],base);assert!(q.get("id").is_none());
            let mut value=example();value["subject_kind"]=json!(subject);
            assert_eq!(p.completed("workflow_preset_favorite_load",&json!({"result":{"preset":value}})),Some(value));
            assert_eq!(p.selected,"set1");
        }
    }
    #[test]
    fn workflow_preset_button_sends_one_bound_request() {
        let ctx=egui::Context::default();let mut p=panel();p.pending=None;p.bundles.push(json!({"id":"set1","label":"人像组合"}));
        frame(&ctx,&mut p,vec![]);let header=point(&p,"header");
        frame(&ctx,&mut p,vec![egui::Event::PointerMoved(header),mouse(header,true)]);frame(&ctx,&mut p,vec![mouse(header,false)]);
        frame(&ctx,&mut p,vec![]);frame(&ctx,&mut p,vec![]);
        let load=point(&p,"load");frame(&ctx,&mut p,vec![egui::Event::PointerMoved(load),mouse(load,true)]);
        let q=frame(&ctx,&mut p,vec![mouse(load,false)]).expect("one load request");
        assert_eq!(q["op"],"workflow_preset_load");assert_eq!(q["id"],"set1");assert_eq!(q["subject_kind"],"portrait");assert_eq!(q["project"],"project");assert_eq!(q["expected_version"],"v1");
        assert!(p.pending.is_some());
    }
    #[test]
    fn direct_delete_button_binds_selected_snapshot_without_applying_it() {
        let ctx=egui::Context::default();let mut p=panel();p.pending=None;
        let mut selected=example();selected["label"]=json!("用户预设");selected["created_at"]=json!("synthetic");
        p.bundles.push(selected.clone());p.direct_ids.push("set1".into());
        frame(&ctx,&mut p,vec![]);let header=point(&p,"header");
        frame(&ctx,&mut p,vec![egui::Event::PointerMoved(header),mouse(header,true)]);frame(&ctx,&mut p,vec![mouse(header,false)]);
        frame(&ctx,&mut p,vec![]);frame(&ctx,&mut p,vec![]);
        let button=point(&p,"delete_direct");frame(&ctx,&mut p,vec![egui::Event::PointerMoved(button),mouse(button,true)]);
        let q=frame(&ctx,&mut p,vec![mouse(button,false)]).expect("direct delete request");
        assert_eq!(q["op"],"workflow_preset_favorite_delete");assert_eq!(q["id"],"set1");assert_eq!(q["subject_kind"],"portrait");assert_eq!(q["expected"],selected);
        assert!(p.pending.is_none());
        assert!(direct_management_response_matches(&q,&json!({"result":{"deleted_id":"set1","subject_kind":"portrait"}})));
        assert!(!direct_management_response_matches(&q,&json!({"result":{"deleted_id":"other","subject_kind":"portrait"}})));
        assert!(!direct_management_response_matches(&q,&json!({"result":{"deleted_id":"set1","subject_kind":"figurine"}})));
    }
    #[test]
    fn workflow_preset_requires_full_both_parts_and_correct_scope() {
        let value=example();assert!(valid_bundle(&value));
        let mut p=panel();assert_eq!(p.completed("workflow_preset_load",&json!({"result":{"preset":value}})),Some(value.clone()));
        let mut p=panel();let mut invalid=value.clone();invalid["parameters"]["exposure"]=json!(99);assert!(p.completed("workflow_preset_load",&json!({"result":{"preset":invalid}})).is_none());
        let mut p=panel();let mut invalid=value.clone();invalid["recipe"]["alignment"]["dx"]=json!(1);assert!(p.completed("workflow_preset_load",&json!({"result":{"preset":invalid}})).is_none());
        let mut p=panel();p.sync("project", "v2");assert!(p.completed("workflow_preset_load",&json!({"result":{"preset":value}})).is_none());
        let mut p=panel();p.subject="figurine".into();assert!(p.completed("workflow_preset_load",&json!({"result":{"preset":value}})).is_none());
    }
    #[test]
    fn workflow_preset_applies_parameters_as_drafts() {
        let value=example();let mut p=panel();let chosen=p.completed("workflow_preset_load",&json!({"result":{"preset":value}})).expect("valid preset");
        let mut fast=super::super::fast_preview::FastPreviewPanel::default();fast.sync("project","v1",[128,96]);
        let before=fast.inspect();fast.apply_workflow_tone(&chosen["parameters"],s(&chosen,"subject_kind"));let after=fast.inspect();
        assert_eq!(after["adjustments"]["exposure"],0.4);assert_eq!(before["crop_rect"],after["crop_rect"]);assert_eq!(before["mask_id"],after["mask_id"]);assert!(after["revision"].as_u64()>before["revision"].as_u64());
        let mut quality=super::super::quality::QualityPanel::default();quality.sync("project","v1",[128,96],None);quality.apply_workflow_recipe(&chosen["recipe"],s(&chosen,"subject_kind"));
        assert_eq!(quality.inspect()["alignment"],json!({"dx":0.0,"dy":0.0,"scale":1.0}));
    }
    #[test]
    fn workflow_model_snapshot_keeps_current_photo_selection_separate_and_never_revives_after_change() {
        let mut p=panel();
        let quality=json!({"subject_kind":"portrait","recipe":example()["recipe"],"local_task_draft":true});
        let mut fast=json!({"project":"project","expected_version":"v1","kind":"tone","subject_kind":"portrait","adjustments":example()["parameters"],"crop_rect":[0,0,100,100],"mask_id":"first-mask"});
        assert!(p.selected_for_model("project","v1",&quality,&fast).is_null());
        p.capture_model_snapshot(quality.clone(),&fast);
        fast["crop_rect"]=json!([5,6,20,30]);fast["mask_id"]=json!("current-photo-mask");
        let selected=p.selected_for_model("project","v1",&quality,&fast);
        assert_eq!(selected["interpretation"],"user_selected_preset_starting_point_not_current_plan_or_authorization");
        assert_eq!(selected["contains_current_selection_or_mask"],false);
        assert!(!selected.to_string().contains("current-photo-mask"));
        assert!(!selected.to_string().contains("crop_rect"));
        fast["adjustments"]["exposure"]=json!(0.5);
        assert!(p.selected_for_model("project","v1",&quality,&fast).is_null());
        fast["adjustments"]["exposure"]=json!(0.4);
        assert!(p.selected_for_model("project","v1",&quality,&fast).is_null());
        p.capture_model_snapshot(quality.clone(),&fast);
        let mut changed=quality.clone();changed["recipe"]["prompt"]=json!("changed");
        assert!(p.selected_for_model("project","v1",&changed,&fast).is_null());
        assert!(p.selected_for_model("project","v1",&quality,&fast).is_null());
        p.capture_model_snapshot(quality.clone(),&fast);
        fast["subject_kind"]=json!("figurine");
        assert!(p.selected_for_model("project","v1",&quality,&fast).is_null());
        fast["subject_kind"]=json!("portrait");
        assert!(p.selected_for_model("project","v1",&quality,&fast).is_null());
        p.capture_model_snapshot(quality.clone(),&fast);
        p.sync("other-project","v1");p.sync("project","v1");
        assert!(p.selected_for_model("project","v1",&quality,&fast).is_null());
    }
    #[test]
    fn explicit_share_captures_edited_draft_without_applying_or_disclosing_photo_selection() {
        let ctx=egui::Context::default();let mut p=panel();p.pending=None;
        let mut quality=json!({"subject_kind":"portrait","recipe":example()["recipe"],"local_task_draft":true});
        quality["recipe"]["prompt"]=json!("用户微调后的任务");
        quality["recipe"]["alignment"]=json!({"dx":12,"dy":3,"scale":1.1});
        let mut fast=json!({"subject_kind":"portrait","project":"project","expected_version":"v1","kind":"tone","adjustments":example()["parameters"],"crop_rect":[10,20,30,40],"mask_id":"private-mask"});
        fast["adjustments"]["exposure"]=json!(0.7);
        let before=(quality.clone(),fast.clone());
        assert!(p.selected_for_model("project","v1",&quality,&fast).is_null());
        frame_drafts(&ctx,&mut p,vec![],&quality,&fast);let button=point(&p,"share_draft");
        assert!(frame_drafts(&ctx,&mut p,vec![egui::Event::PointerMoved(button),mouse(button,true)],&quality,&fast).is_none());
        assert!(frame_drafts(&ctx,&mut p,vec![mouse(button,false)],&quality,&fast).is_none());
        assert_eq!((quality.clone(),fast.clone()),before);
        let selected=p.selected_for_model("project","v1",&quality,&fast);
        assert_eq!(selected["interpretation"],"user_shared_current_draft_not_confirmed_plan_or_authorization");
        assert_eq!(selected["task"]["prompt"],"用户微调后的任务");assert_eq!(selected["tone_parameters"]["exposure"],0.7);
        assert_eq!(selected["contains_current_selection_or_mask"],false);assert_eq!(selected["automatically_applies_edits"],false);
        for secret in ["private-mask","crop_rect","alignment","set1"] {assert!(!selected.to_string().contains(secret));}
        fast["adjustments"]["exposure"]=json!(0.8);
        assert!(p.selected_for_model("project","v1",&quality,&fast).is_null());
        fast["adjustments"]["exposure"]=json!(0.7);
        assert!(p.selected_for_model("project","v1",&quality,&fast).is_null());
        assert!(p.share_current_draft(true,&quality,&fast));
        p.sync("project","v2");p.sync("project","v1");
        assert!(p.selected_for_model("project","v1",&quality,&fast).is_null());
    }
    #[test]
    fn share_requires_current_scope_matching_subject_and_valid_draft() {
        let mut p=WorkflowPanel::default();p.sync("project","v1");
        let quality=json!({"subject_kind":"figurine","recipe":example()["recipe"]});
        let mut fast=json!({"subject_kind":"figurine","project":"project","expected_version":"v1","kind":"tone","adjustments":example()["parameters"]});
        assert!(!p.share_current_draft(true,&quality,&fast),"unverified source cannot be shared");
        p.sync_model_source(Some(("test-project".into(),"test-sha".into())));
        assert!(!p.share_current_draft(false,&quality,&fast));
        fast["expected_version"]=json!("old");assert!(!p.share_current_draft(true,&quality,&fast));
        fast["expected_version"]=json!("v1");fast["subject_kind"]=json!("portrait");assert!(!p.share_current_draft(true,&quality,&fast));
        fast["subject_kind"]=json!("figurine");fast["adjustments"]["exposure"]=json!(99);assert!(!p.share_current_draft(true,&quality,&fast));
        fast["adjustments"]["exposure"]=json!(0.4);assert!(p.share_current_draft(true,&quality,&fast));
        let selected=p.selected_for_model("project","v1",&quality,&fast);assert_eq!(selected["subject_kind"],"figurine");
        p.set_subject("portrait");assert!(p.selected_for_model("project","v1",&quality,&fast).is_null());
    }
    #[test]
    fn blank_task_cannot_be_shared_via_button() {
        let ctx=egui::Context::default();let mut p=WorkflowPanel::default();p.sync("project","v1");
        let mut quality=json!({"subject_kind":"portrait","recipe":example()["recipe"]});quality["recipe"]["prompt"]=json!("  \n  ");
        let fast=json!({"subject_kind":"portrait","project":"project","expected_version":"v1","kind":"tone","adjustments":example()["parameters"]});
        frame_drafts(&ctx,&mut p,vec![],&quality,&fast);let button=point(&p,"share_draft");
        frame_drafts(&ctx,&mut p,vec![egui::Event::PointerMoved(button),mouse(button,true)],&quality,&fast);
        assert!(frame_drafts(&ctx,&mut p,vec![mouse(button,false)],&quality,&fast).is_none());
        assert!(p.selected_for_model("project","v1",&quality,&fast).is_null());
    }
}

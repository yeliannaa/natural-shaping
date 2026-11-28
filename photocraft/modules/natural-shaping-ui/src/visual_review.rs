//! Bounded external visual review. Claims are private; imported observations never imply
//! that a model or a human actually inspected an image merely because the bridge ran.
use super::{PreviewPixels, s};
use egui::Color32;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Observation {
    version_id: String,
    objective_id: String,
    benefit: String,
    details: String,
    benefit_note: String,
    details_note: String,
    evidence_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    issue_rect: Option<[i32; 4]>,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Completion {
    observations: Vec<Observation>,
    observed_assets: Vec<String>,
    reviewer: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    observed_reference_ids: Vec<String>,
}

#[derive(Default)]
pub struct VisualReviewPanel {
    project: String,
    current: String,
    state: Value,
    comparison: Value,
    comparison_id: String,
    candidate: String,
    task: Value,
    claim_token: String,
    expires_at: String,
    import_json: String,
    result: Value,
    reason: String,
    navigate: Option<String>,
    followup: Option<Value>,
    message: String,
    error: bool,
    controls: Value,
    reference_assets: BTreeMap<String, (String, egui::TextureHandle)>,
}
impl VisualReviewPanel {
    pub fn reset(&mut self) {
        *self = Self::default();
    }
    pub fn clear_private_claim(&mut self) {
        self.claim_token.clear();
        self.expires_at.clear();
        self.import_json.clear();
    }
    pub fn sync(&mut self, project: &str, current: &str) {
        if self.project != project || self.current != current {
            self.reset();
            self.project = project.into();
            self.current = current.into();
        }
    }
    fn clear_task(&mut self) {
        self.task = Value::Null;
        self.claim_token.clear();
        self.expires_at.clear();
        self.import_json.clear();
        self.result = Value::Null;
        self.followup = None;
        self.reference_assets.clear();
    }
    pub fn take_tab(&mut self) -> Option<String> {
        self.navigate.take()
    }
    pub fn take_followup(&mut self) -> Option<Value> {
        self.followup.take()
    }
    pub fn inspect(&self) -> Value {
        json!({"project":self.project,"current_version":self.current,"state":self.state,"comparison_id":self.comparison_id,
            "candidate_version":self.candidate,"task":self.task,"has_private_claim":!self.claim_token.is_empty(),
            "expires_at":self.expires_at,"result":self.result,"import_size":self.import_json.len(),
            "message":self.message,"error":self.error,"controls":self.controls})
    }
    pub fn aborted(&mut self, message: &str) {
        self.message = message.into();
        self.error = true;
    }
    fn request(&self, op: &str) -> Value {
        json!({"op":op,"project":self.project,"expected_version":self.current})
    }
    fn task_request(&self, op: &str) -> Result<Value, String> {
        if s(&self.task, "id").is_empty() || s(&self.task, "input_version") != self.current {
            return Err("请先准备当前底图与候选的看图任务".into());
        }
        let mut q = self.request(op);
        q["review_id"] = json!(s(&self.task, "id"));
        Ok(q)
    }
    fn complete_request(&self) -> Result<Value, String> {
        let mut q = self.task_request("visual_review_complete")?;
        if self.claim_token.is_empty() {
            return Err("先领取复核任务，再由实际看图的复核者提交观察".into());
        }
        if self.import_json.len() > 262_144 {
            return Err("观察 JSON 超出 256KB 限制".into());
        }
        let imported: Completion = serde_json::from_str(&self.import_json)
            .map_err(|e| format!("观察 JSON 格式错误：{e}"))?;
        validate_completion(&self.task, &imported)?;
        q["claim_token"] = json!(self.claim_token);
        q["observations"] = json!(imported.observations);
        q["observed_assets"] = json!(imported.observed_assets);
        q["reviewer"] = json!(imported.reviewer);
        if !imported.observed_reference_ids.is_empty() {
            q["observed_reference_ids"] = json!(imported.observed_reference_ids);
        }
        Ok(q)
    }
    pub fn completed(&mut self, op: &str, response: &Value) {
        let r = response.get("result").unwrap_or(&Value::Null);
        if op == "treatment_state" {
            if let Some(c) = r.get("selected_comparison").filter(|c| !c.is_null()) {
                if self.comparison_id != s(c, "id") {
                    self.clear_task();
                    self.candidate.clear();
                }
                self.comparison_id = s(c, "id").into();
                self.comparison = c.clone();
                if self.candidate.is_empty() {
                    self.candidate = c
                        .pointer("/version_ids/0")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .into();
                }
            } else {
                self.comparison = Value::Null;
                self.comparison_id.clear();
                self.candidate.clear();
                self.clear_task();
            }
        }
        if op == "visual_review_state" {
            self.state = r.clone();
        }
        if let Some(task) = r
            .get("task")
            .or_else(|| r.get("selected_task"))
            .filter(|t| !t.is_null())
        {
            if s(task, "input_version") == self.current {
                if s(task, "id") != s(&self.task, "id") {
                    self.clear_task();
                }
                self.task = task.clone();
                if !matches!(s(task, "status"), "claimed" | "submitting") {
                    self.clear_private_claim();
                } else if s(task, "status") == "submitting" {
                    if task["claim_expired"] == true {
                        self.claim_token.clear();
                        self.expires_at.clear();
                    }
                    if let Some(payload) = task.get("pending_payload").filter(|p| p.is_object()) {
                        self.import_json =
                            serde_json::to_string_pretty(payload).unwrap_or_default();
                    }
                }
                self.comparison_id = s(task, "comparison_id").into();
                self.candidate = s(task, "version_id").into();
            } else {
                self.clear_task();
                self.aborted("当前底图已改变，旧任务未载入；请重新准备复核。");
                return;
            }
        }
        if op == "visual_review_claim" {
            self.claim_token = s(r, "claim_token").into();
            self.expires_at = s(r, "expires_at").into();
        }
        if matches!(
            op,
            "visual_review_complete" | "visual_review_cancel" | "visual_review_reopen"
        ) {
            self.claim_token.clear();
            self.expires_at.clear();
            self.import_json.clear();
        }
        if op == "visual_review_complete" {
            self.result = r.clone();
        }
        if handles_response(op) {
            self.error = false;
            self.message = if op == "visual_review_claim" {
                if self.task["recovery_required"] == true {
                    "已重新领取；继续提交保存的原观察即可完成恢复。"
                } else {
                    "任务已领取；请实际查看任务包中的整图、原尺寸局部和完整关联部位。"
                }
            } else if op == "visual_review_complete" {
                "观察已记录，可在方案评审中定位问题并准备返修。"
            } else {
                "复核任务已更新。"
            }
            .into();
        }
    }
    pub fn completed_with_assets(
        &mut self,
        op: &str,
        response: &Value,
        assets: Vec<(String, PreviewPixels)>,
        ctx: &egui::Context,
    ) {
        self.completed(op, response);
        if handles_response(op) {
            self.reference_assets.clear();
            let expected = self
                .task
                .pointer("/packet/aesthetic_references")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            for (role, pixels) in assets {
                if s(&self.task, "input_version") != self.current
                    || !expected.iter().any(|reference| {
                        role == format!("reference-{}", s(reference, "id"))
                            && pixels.path == s(reference, "image_path")
                    })
                {
                    continue;
                }
                let texture = ctx.load_texture(
                    format!("visual-{role}"),
                    egui::ColorImage::from_rgba_unmultiplied(
                        [pixels.width, pixels.height],
                        &pixels.pixels,
                    ),
                    egui::TextureOptions::LINEAR,
                );
                self.reference_assets.insert(role, (pixels.path, texture));
            }
        }
    }
    pub fn ui(&mut self, ui: &mut egui::Ui) -> Option<Value> {
        self.controls = json!({"panel_clip_rect":rect(ui.clip_rect())});
        if self.project.is_empty() || self.current.is_empty() {
            ui.label("请先打开自然美型项目。");
            return None;
        }
        let mut request = None;
        ui.strong("主动看图复核与问题定位");
        ui.label("先准备单候选的完整证据包，交给实际看图的 Codex 或复核者。这里负责领取、证据绑定和导入观察。");
        ui.horizontal_wrapped(|ui| {
            let b = ui.button("读取现有目标对照");
            self.controls["load_comparison_rect"] = rect(b.rect);
            if b.clicked() {
                request = Some(self.request("treatment_state"));
            }
            let b = ui.button("刷新复核任务");
            self.controls["state_rect"] = rect(b.rect);
            if b.clicked() {
                request = Some(self.request("visual_review_state"));
            }
        });
        let previous = self.candidate.clone();
        ui.label(format!("目标对照：{}", self.comparison_id));
        egui::ComboBox::from_id_salt("visual-review-candidate")
            .selected_text(if self.candidate.is_empty() {
                "选择候选"
            } else {
                &self.candidate
            })
            .show_ui(ui, |ui| {
                for version in self
                    .comparison
                    .get("version_ids")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                {
                    ui.selectable_value(&mut self.candidate, version.into(), version);
                }
            });
        if previous != self.candidate {
            self.clear_task();
        }
        ui.horizontal_wrapped(|ui| {
            let b = ui.add_enabled(
                !self.comparison_id.is_empty() && !self.candidate.is_empty(),
                egui::Button::new("准备该候选的完整看图任务"),
            );
            self.controls["prepare_rect"] = rect(b.rect);
            if b.clicked() {
                let mut q = self.request("visual_review_prepare");
                q["comparison_id"] = json!(self.comparison_id);
                q["version_id"] = json!(self.candidate);
                request = Some(q);
            }
            let b = ui.add_enabled(
                !self.comparison_id.is_empty() && !self.candidate.is_empty(),
                egui::Button::new("打开完整720对照与原尺寸证据"),
            );
            self.controls["compare_rect"] = rect(b.rect);
            if b.clicked() {
                let mut q = self.request("treatment_state");
                q["comparison_id"] = json!(self.comparison_id);
                q["version_id"] = json!(self.candidate);
                self.navigate = Some("treatment".into());
                request = Some(q);
            }
        });
        let tasks = self
            .state
            .get("tasks")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if !tasks.is_empty() {
            ui.collapsing("已保存的看图任务", |ui| {
                for task in &tasks {
                    ui.horizontal(|ui| {
                        ui.label(format!("{} · {}", s(task, "id"), s(task, "status")));
                        if ui.button("载入").clicked() {
                            let mut q = self.request("visual_review_state");
                            q["review_id"] = json!(s(task, "id"));
                            request = Some(q);
                        }
                    });
                }
            });
        }
        if !self.task.is_null() {
            let recovering =
                s(&self.task, "status") == "submitting" && self.task["recovery_required"] == true;
            let pending_snapshot = recovering
                && self
                    .task
                    .get("pending_payload")
                    .is_some_and(Value::is_object);
            ui.separator();
            ui.label(format!(
                "{} · {} · {}个证据视图",
                s(&self.task, "id"),
                s(&self.task, "status"),
                self.task["evidence_count"]
            ));
            ui.horizontal_wrapped(|ui| {
                let b = ui.add_enabled(
                    (self.claim_token.is_empty()
                        && matches!(s(&self.task, "status"), "queued" | "expired"))
                        || recovering,
                    egui::Button::new(if recovering {
                        "重新领取并恢复原提交"
                    } else {
                        "领取看图任务"
                    }),
                );
                self.controls["claim_rect"] = rect(b.rect);
                if b.clicked() {
                    match self.task_request("visual_review_claim") {
                        Ok(q) => request = Some(q),
                        Err(e) => self.aborted(&e),
                    }
                }
                if ui.button("复制证据任务包").clicked() {
                    ui.ctx().copy_text(
                        serde_json::to_string_pretty(&self.task["packet"]).unwrap_or_default(),
                    );
                }
                if ui.button("导出证据任务包").clicked()
                    && let Some(path) = rfd::FileDialog::new()
                        .set_file_name("visual-review-packet.json")
                        .save_file()
                {
                    match serde_json::to_vec_pretty(&self.task["packet"])
                        .map_err(|e| e.to_string())
                        .and_then(|data| std::fs::write(path, data).map_err(|e| e.to_string()))
                    {
                        Ok(()) => self.message = "任务包已导出，未包含领取令牌。".into(),
                        Err(e) => self.aborted(&e),
                    }
                }
            });
            if !self.claim_token.is_empty() {
                ui.small(format!(
                    "本窗口已领取，截止 {}；关闭、切换底图或候选会清除本窗口令牌。",
                    self.expires_at
                ));
            }
            if recovering {
                ui.label(if pending_snapshot {
                    "已有中断提交，原观察已恢复；重新领取后继续提交这份记录。"
                } else {
                    "已有中断提交，请重新领取并导入原来的观察JSON继续恢复。"
                });
                ui.small(format!(
                    "原观察校验值：{}",
                    s(&self.task, "pending_payload_sha256")
                ));
            }
            ui.collapsing("验收目标与完整证据目录", |ui| {
                for goal in self
                    .task
                    .pointer("/packet/objectives")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    ui.strong(s(goal, "label"));
                    ui.label(s(goal, "target"));
                    ui.small(format!("检查项：{}", goal["checks"]));
                }
                for evidence in self
                    .task
                    .pointer("/packet/evidence")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    ui.label(format!(
                        "{} · {} · {}",
                        s(evidence, "id"),
                        s(evidence, "view"),
                        s(evidence, "comparison")
                    ));
                    ui.monospace(s(evidence, "before_path"));
                    ui.monospace(s(evidence, "after_path"));
                }
            });
            let references = self
                .task
                .pointer("/packet/aesthetic_references")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            if !references.is_empty() {
                ui.strong("本候选实际使用的图片参考");
                ui.small("按声明用途评价；不同人的图片只比较风格，不迁移身份。实际看过后在观察JSON填写 observed_reference_ids。");
                for reference in references {
                    let id = s(&reference, "id");
                    ui.label(format!(
                        "{} · {} · 借鉴 {} · {}",
                        id,
                        s(&reference, "label"),
                        reference["targets"],
                        s(&reference, "identity")
                    ));
                    if let Some((path, texture)) =
                        self.reference_assets.get(&format!("reference-{id}"))
                        && path == s(&reference, "image_path")
                    {
                        let size = texture.size_vec2();
                        ui.image((texture.id(), size * (240.0 / size.x.max(size.y)).min(1.0)));
                    } else {
                        ui.colored_label(Color32::YELLOW, "参考小图未加载；请刷新后核对实际图片。");
                    }
                    ui.small(format!(
                        "输入像素 SHA256：{}",
                        reference
                            .pointer("/image/sha256")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                    ));
                }
            }
            ui.label("导入实际看图后的结构化观察。未查看的细节保留 uninspected；发现瑕疵需填写实际问题区域。");
            if ui
                .add_enabled(!pending_snapshot, egui::Button::new("从JSON文件导入观察"))
                .clicked()
                && let Some(path) = rfd::FileDialog::new()
                    .add_filter("观察 JSON", &["json"])
                    .pick_file()
            {
                match std::fs::metadata(&path)
                    .map_err(|e| e.to_string())
                    .and_then(|m| {
                        if m.len() > 262_144 {
                            Err("观察 JSON 超出 256KB 限制".into())
                        } else {
                            std::fs::read_to_string(path).map_err(|e| e.to_string())
                        }
                    }) {
                    Ok(data) => self.import_json = data,
                    Err(e) => self.aborted(&e),
                }
            }
            let input=ui.add(egui::TextEdit::multiline(&mut self.import_json).code_editor().interactive(!pending_snapshot).desired_width(f32::INFINITY).desired_rows(8).hint_text("{\"observations\": [...], \"observed_assets\": [...], \"reviewer\": \"实际复核者\"}"));
            self.controls["import_json_rect"] = rect(input.rect);
            let b = ui.add_enabled(
                !self.claim_token.is_empty(),
                egui::Button::new("提交已看图观察并登记问题"),
            );
            self.controls["complete_rect"] = rect(b.rect);
            if b.clicked() {
                match self.complete_request() {
                    Ok(q) => request = Some(q),
                    Err(e) => self.aborted(&e),
                }
            }
            if !self.result.is_null() {
                ui.label(format!(
                    "新增问题：{}　已复核解决：{}",
                    self.result["issue_ids"], self.result["resolved_issue_ids"]
                ));
                for recommendation in self
                    .result
                    .get("recommendations")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    ui.label(format!(
                        "{} · {}",
                        s(recommendation, "action"),
                        s(recommendation, "note")
                    ));
                }
            }
            ui.collapsing("取消或重新准备", |ui| {
                ui.text_edit_singleline(&mut self.reason);
                for (op, label) in [
                    ("visual_review_cancel", "取消该任务"),
                    ("visual_review_reopen", "重新开放该任务"),
                ] {
                    if ui
                        .add_enabled(
                            self.reason.trim().chars().count() >= 8,
                            egui::Button::new(label),
                        )
                        .clicked()
                    {
                        match self.task_request(op) {
                            Ok(mut q) => {
                                q["reason"] = json!(self.reason);
                                request = Some(q)
                            }
                            Err(e) => self.aborted(&e),
                        }
                    }
                }
            });
        }
        if !self.message.is_empty() {
            ui.colored_label(
                if self.error {
                    Color32::LIGHT_RED
                } else {
                    ui.visuals().text_color()
                },
                &self.message,
            );
        }
        request
    }
}
fn validate_completion(task: &Value, imported: &Completion) -> Result<(), String> {
    if imported.reviewer.trim().is_empty() {
        return Err("请填写实际复核者".into());
    }
    let expected = task
        .pointer("/packet/evidence")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|e| s(e, "id").to_string())
        .collect::<BTreeSet<_>>();
    let viewed = imported
        .observed_assets
        .iter()
        .cloned()
        .collect::<BTreeSet<_>>();
    if viewed != expected || viewed.len() != imported.observed_assets.len() {
        return Err("已看证据编号必须完整、唯一并精确对应本任务".into());
    }
    let reference_ids = task
        .pointer("/packet/aesthetic_references")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|r| s(r, "id").to_string())
        .collect::<BTreeSet<_>>();
    let observed_references = imported
        .observed_reference_ids
        .iter()
        .cloned()
        .collect::<BTreeSet<_>>();
    if observed_references != reference_ids
        || observed_references.len() != imported.observed_reference_ids.len()
    {
        return Err("请实际查看所有已选参考，并填写完整且唯一的 observed_reference_ids".into());
    }
    let goals = task
        .pointer("/packet/objectives")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if !(1..=16).contains(&imported.observations.len()) {
        return Err("请提供1到16条真实观察，并覆盖全部目标".into());
    }
    let mut seen = BTreeSet::new();
    let mut pair_states = BTreeMap::new();
    let mut failed_positions = BTreeSet::new();
    for o in &imported.observations {
        if o.version_id != s(task, "version_id") {
            return Err("候选或目标编号与当前任务不符".into());
        }
        let goal = goals
            .iter()
            .find(|g| s(g, "id") == o.objective_id)
            .ok_or("观察含有其他任务的目标")?;
        let required = goal["required_evidence_ids"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect::<BTreeSet<_>>();
        let given = o.evidence_ids.iter().cloned().collect::<BTreeSet<_>>();
        if given != required || given.len() != o.evidence_ids.len() {
            return Err("每个目标必须绑定其完整、唯一证据编号".into());
        }
        if !["improved", "unchanged", "worse", "uninspected"].contains(&o.benefit.as_str())
            || !["passed", "failed", "uninspected"].contains(&o.details.as_str())
        {
            return Err("改善程度或细节状态不受支持".into());
        }
        let failed = matches!(o.benefit.as_str(), "unchanged" | "worse") || o.details == "failed";
        if pair_states
            .get(&o.objective_id)
            .is_some_and(|previous| !failed || !previous)
        {
            return Err("同一目标只能登记多处不同的失败位置，不能混入通过结论".into());
        }
        if failed {
            let position = o.issue_rect.ok_or("发现问题时需填写实际瑕疵的原尺寸区域")?;
            if !failed_positions.insert((o.objective_id.clone(), position)) {
                return Err("同一目标的失败位置不能重复登记".into());
            }
        } else if o.issue_rect.is_some() {
            return Err("只有真实失败观察才能填写瑕疵位置".into());
        }
        pair_states.insert(o.objective_id.clone(), failed);
        seen.insert(o.objective_id.clone());
        if o.benefit_note.trim().chars().count() < 8 || o.details_note.trim().chars().count() < 8 {
            return Err("请具体说明改善与细节观察，分别至少8个字".into());
        }
    }
    let required_goals = goals
        .iter()
        .map(|g| s(g, "id").to_string())
        .collect::<BTreeSet<_>>();
    if seen != required_goals {
        return Err("每个目标都需提供真实观察，未查看的目标请明确标为uninspected".into());
    }
    Ok(())
}
fn rect(r: egui::Rect) -> Value {
    json!([r.min.x, r.min.y, r.max.x, r.max.y])
}
pub fn handles_response(op: &str) -> bool {
    matches!(
        op,
        "visual_review_prepare"
            | "visual_review_claim"
            | "visual_review_complete"
            | "visual_review_state"
            | "visual_review_cancel"
            | "visual_review_reopen"
    )
}

pub fn asset_paths(op: &str, response: &Value) -> Vec<(String, String)> {
    if !handles_response(op) {
        return vec![];
    }
    response
        .get("result")
        .and_then(|r| r.get("task").or_else(|| r.get("selected_task")))
        .and_then(|t| t.pointer("/packet/aesthetic_references"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|r| {
            r.get("image_path")
                .and_then(Value::as_str)
                .map(|path| (format!("reference-{}", s(r, "id")), path.into()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn task() -> Value {
        json!({"id":"r1","input_version":"v1","version_id":"v2","status":"queued","packet":{"objectives":[{"id":"o1","required_evidence_ids":["e1","e2"]}],"evidence":[{"id":"e1"},{"id":"e2"}]}})
    }
    fn observation() -> Value {
        json!({"observations":[{"version_id":"v2","objective_id":"o1","benefit":"improved","details":"passed","benefit_note":"整图明暗更加均衡通透","details_note":"眼唇妆容和衣料纹理保留","evidence_ids":["e1","e2"]}],"observed_assets":["e1","e2"],"reviewer":"实际看图者"})
    }
    #[test]
    fn state_never_exposes_claim_or_observation_json() {
        let mut p = VisualReviewPanel::default();
        p.sync("p", "v1");
        p.completed(
            "visual_review_claim",
            &json!({"result":{"task":task(),"claim_token":"private-secret","expires_at":"later"}}),
        );
        p.import_json = observation().to_string();
        let public = p.inspect().to_string();
        assert!(!public.contains("private-secret"));
        assert!(!public.contains("实际看图者"));
        assert_eq!(p.inspect()["has_private_claim"], true);
    }
    #[test]
    fn source_or_project_change_clears_token_task_import() {
        let mut p = VisualReviewPanel::default();
        p.sync("p", "v1");
        p.claim_token = "secret".into();
        p.import_json = "observation".into();
        p.task = task();
        p.sync("p", "v3");
        assert!(p.claim_token.is_empty());
        assert!(p.import_json.is_empty());
        assert!(p.task.is_null());
    }
    #[test]
    fn strict_json_rejects_unknown_fields_and_cross_task_observations() {
        let mut v = observation();
        v["claim_token"] = json!("injected");
        assert!(serde_json::from_value::<Completion>(v).is_err());
        let mut v = observation();
        v["observations"][0]["adopt"] = json!(true);
        assert!(serde_json::from_value::<Completion>(v).is_err());
        let mut v = observation();
        v["observations"][0]["version_id"] = json!("v9");
        assert!(validate_completion(&task(), &serde_json::from_value(v).unwrap()).is_err());
    }
    #[test]
    fn whole_and_all_linked_evidence_are_required_and_unique() {
        let mut v = observation();
        let good: Completion = serde_json::from_value(v.clone()).unwrap();
        assert!(validate_completion(&task(), &good).is_ok());
        v["observed_assets"] = json!(["e1"]);
        assert!(validate_completion(&task(), &serde_json::from_value(v).unwrap()).is_err());
        let mut v = observation();
        v["observations"][0]["evidence_ids"] = json!(["e1", "e1", "e2"]);
        assert!(validate_completion(&task(), &serde_json::from_value(v).unwrap()).is_err());
    }
    #[test]
    fn reference_review_needs_explicit_complete_unique_viewed_ids() {
        let mut t = task();
        t["packet"]["aesthetic_references"] =
            json!([{"id":"r1","targets":["lighting"],"identity":"different_person"}]);
        let mut v = observation();
        assert!(validate_completion(&t, &serde_json::from_value(v.clone()).unwrap()).is_err());
        v["observed_reference_ids"] = json!(["r1"]);
        assert!(validate_completion(&t, &serde_json::from_value(v.clone()).unwrap()).is_ok());
        v["observed_reference_ids"] = json!(["r1", "r1"]);
        assert!(validate_completion(&t, &serde_json::from_value(v).unwrap()).is_err());
        assert!(
            validate_completion(&task(), &serde_json::from_value(observation()).unwrap()).is_ok()
        );
    }
    #[test]
    fn real_reference_review_paths_are_loaded_without_profile_source_paths() {
        let r = json!({"result":{"task":{"packet":{"aesthetic_references":[{"id":"r1","image_path":"project/assets/image.png"}]}}}});
        assert_eq!(
            asset_paths("visual_review_claim", &r),
            vec![("reference-r1".into(), "project/assets/image.png".into())]
        );
        assert!(asset_paths("treatment_state", &r).is_empty());
    }
    #[test]
    fn actual_defect_region_required_for_failure_and_complete_never_adopts() {
        let mut p = VisualReviewPanel::default();
        p.sync("p", "v1");
        p.task = task();
        p.claim_token = "private".into();
        let mut v = observation();
        v["observations"][0]["details"] = json!("failed");
        p.import_json = v.to_string();
        assert!(p.complete_request().is_err());
        v["observations"][0]["issue_rect"] = json!([10, 20, 30, 40]);
        p.import_json = v.to_string();
        let q = p.complete_request().unwrap();
        assert_eq!(q["claim_token"], "private");
        assert!(q.get("adopt").is_none());
    }
    #[test]
    fn stale_claim_response_does_not_attach_to_new_source() {
        let mut p = VisualReviewPanel::default();
        p.sync("p", "v8");
        p.completed(
            "visual_review_claim",
            &json!({"result":{"task":task(),"claim_token":"stale"}}),
        );
        assert!(p.claim_token.is_empty());
        assert!(p.task.is_null());
        assert!(p.error);
    }
    #[test]
    fn actual_claim_click_only_requests_a_lease_and_never_creates_a_verdict() {
        let ctx = egui::Context::default();
        let mut p = VisualReviewPanel::default();
        p.sync("p", "v1");
        p.task = task();
        let mut output = None;
        let mut frame = |p: &mut VisualReviewPanel, events| {
            let mut o = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1200.0, 1200.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    output = p.ui(ui);
                },
            );
            o.textures_delta.clear();
        };
        frame(&mut p, vec![]);
        let r = p.controls["claim_rect"].as_array().unwrap();
        let pos = egui::pos2(
            (r[0].as_f64().unwrap() + r[2].as_f64().unwrap()) as f32 / 2.0,
            (r[1].as_f64().unwrap() + r[3].as_f64().unwrap()) as f32 / 2.0,
        );
        frame(
            &mut p,
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        frame(
            &mut p,
            vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        let q = output.unwrap();
        assert_eq!(q["op"], "visual_review_claim");
        assert_eq!(q["review_id"], "r1");
        assert!(p.claim_token.is_empty());
        assert!(p.result.is_null());
    }
    #[test]
    fn comparison_change_and_workbench_close_clear_private_claim_and_old_json() {
        let mut p = VisualReviewPanel::default();
        p.sync("p", "v1");
        p.task = task();
        p.claim_token = "secret".into();
        p.import_json = observation().to_string();
        p.comparison_id = "c1".into();
        p.completed(
            "treatment_state",
            &json!({"result":{"selected_comparison":{"id":"c2","version_ids":["v3"]}}}),
        );
        assert!(p.claim_token.is_empty());
        assert!(p.import_json.is_empty());
        assert!(p.task.is_null());
        assert_eq!(p.candidate, "v3");
        p.claim_token = "another".into();
        p.import_json = "private observation".into();
        p.clear_private_claim();
        assert!(p.claim_token.is_empty());
        assert!(p.import_json.is_empty());
    }
    #[test]
    fn expired_or_cancelled_state_clears_old_claim_so_lease_can_be_requested_again() {
        let mut p = VisualReviewPanel::default();
        p.sync("p", "v1");
        for status in ["expired", "cancelled", "completed", "queued"] {
            let mut task = task();
            task["status"] = json!(status);
            p.claim_token = "old-private".into();
            p.import_json = observation().to_string();
            p.completed(
                "visual_review_state",
                &json!({"result":{"selected_task":task}}),
            );
            assert!(p.claim_token.is_empty(), "{status}");
            assert!(p.import_json.is_empty(), "{status}");
        }
    }
    fn two_failures() -> Value {
        let mut v = observation();
        let mut first = v["observations"][0].clone();
        first["details"] = json!("failed");
        first["issue_rect"] = json!([10, 20, 30, 40]);
        let mut second = first.clone();
        second["issue_rect"] = json!([60, 80, 20, 25]);
        v["observations"] = json!([first, second]);
        v
    }
    #[test]
    fn same_goal_accepts_distinct_real_failures_and_preserves_both_in_request() {
        let v = two_failures();
        let imported: Completion = serde_json::from_value(v.clone()).unwrap();
        assert!(validate_completion(&task(), &imported).is_ok());
        let mut p = VisualReviewPanel::default();
        p.sync("p", "v1");
        p.task = task();
        p.claim_token = "private".into();
        p.import_json = v.to_string();
        let q = p.complete_request().unwrap();
        assert_eq!(q["observations"].as_array().unwrap().len(), 2);
        assert_ne!(
            q["observations"][0]["issue_rect"],
            q["observations"][1]["issue_rect"]
        );
    }
    #[test]
    fn same_goal_rejects_duplicate_failures_and_mixed_pass_in_either_order() {
        let mut v = two_failures();
        v["observations"][1]["issue_rect"] = v["observations"][0]["issue_rect"].clone();
        assert!(validate_completion(&task(), &serde_json::from_value(v).unwrap()).is_err());
        for pass_first in [false, true] {
            let mut v = two_failures();
            v["observations"][usize::from(pass_first)] = observation()["observations"][0].clone();
            assert!(validate_completion(&task(), &serde_json::from_value(v).unwrap()).is_err());
        }
    }
    #[test]
    fn visual_batch_is_bounded_and_must_cover_every_declared_goal() {
        let mut v = observation();
        v["observations"] = json!([]);
        assert!(validate_completion(&task(), &serde_json::from_value(v).unwrap()).is_err());
        let mut v = two_failures();
        v["observations"] = json!(vec![v["observations"][0].clone(); 17]);
        assert!(validate_completion(&task(), &serde_json::from_value(v).unwrap()).is_err());
        let mut t = task();
        t["packet"]["objectives"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":"o2","required_evidence_ids":["e1","e2"]}));
        assert!(validate_completion(&t, &serde_json::from_value(two_failures()).unwrap()).is_err());
    }
    fn pending_task() -> Value {
        let mut t = task();
        t["status"] = json!("submitting");
        t["recovery_required"] = json!(true);
        t["claim_expired"] = json!(false);
        t["pending_payload"] = two_failures();
        t["pending_payload_sha256"] = json!("verified-pending-sha");
        t
    }
    #[test]
    fn submitting_state_keeps_valid_claim_and_original_observations() {
        let mut p = VisualReviewPanel::default();
        p.sync("p", "v1");
        p.task = pending_task();
        p.claim_token = "valid-private".into();
        p.import_json = two_failures().to_string();
        p.completed(
            "visual_review_state",
            &json!({"result":{"selected_task":pending_task()}}),
        );
        assert_eq!(p.claim_token, "valid-private");
        assert_eq!(
            serde_json::from_str::<Value>(&p.import_json).unwrap(),
            two_failures()
        );
        assert_eq!(
            p.complete_request().unwrap()["observations"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
    }
    #[test]
    fn restarted_submitting_task_restores_snapshot_and_new_claim_can_complete_it_exactly() {
        let mut p = VisualReviewPanel::default();
        p.sync("p", "v1");
        p.completed(
            "visual_review_state",
            &json!({"result":{"selected_task":pending_task()}}),
        );
        assert!(p.claim_token.is_empty());
        assert_eq!(
            serde_json::from_str::<Value>(&p.import_json).unwrap(),
            two_failures()
        );
        p.completed("visual_review_claim",&json!({"result":{"task":pending_task(),"claim_token":"replacement-private","expires_at":"later"}}));
        let q = p.complete_request().unwrap();
        assert_eq!(q["claim_token"], "replacement-private");
        for field in ["reviewer", "observations", "observed_assets"] {
            assert_eq!(q[field], two_failures()[field]);
        }
        assert!(!p.inspect().to_string().contains("replacement-private"));
    }
    #[test]
    fn expired_legacy_pending_claim_clears_only_token_and_preserves_original_json() {
        let mut p = VisualReviewPanel::default();
        p.sync("p", "v1");
        let mut t = pending_task();
        t["claim_expired"] = json!(true);
        t["pending_payload"] = Value::Null;
        p.task = t.clone();
        p.claim_token = "expired-private".into();
        p.import_json = two_failures().to_string();
        p.completed(
            "visual_review_state",
            &json!({"result":{"selected_task":t}}),
        );
        assert!(p.claim_token.is_empty());
        assert_eq!(
            serde_json::from_str::<Value>(&p.import_json).unwrap(),
            two_failures()
        );
    }
    #[test]
    fn actual_submitting_claim_button_allows_restart_recovery_without_erasing_snapshot() {
        let ctx = egui::Context::default();
        let mut p = VisualReviewPanel::default();
        p.sync("p", "v1");
        p.completed(
            "visual_review_state",
            &json!({"result":{"selected_task":pending_task()}}),
        );
        let mut output = None;
        let mut frame = |p: &mut VisualReviewPanel, events| {
            let mut o = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1200.0, 1200.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    output = p.ui(ui);
                },
            );
            o.textures_delta.clear();
        };
        frame(&mut p, vec![]);
        let r = p.controls["claim_rect"].as_array().unwrap();
        let pos = egui::pos2(
            (r[0].as_f64().unwrap() + r[2].as_f64().unwrap()) as f32 / 2.0,
            (r[1].as_f64().unwrap() + r[3].as_f64().unwrap()) as f32 / 2.0,
        );
        frame(
            &mut p,
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        frame(
            &mut p,
            vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert_eq!(output.unwrap()["op"], "visual_review_claim");
        assert_eq!(
            serde_json::from_str::<Value>(&p.import_json).unwrap(),
            two_failures()
        );
        assert!(p.claim_token.is_empty());
    }
}

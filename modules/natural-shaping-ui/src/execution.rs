//! Confirmed source plans become bounded, explicitly submitted work. Never adopts a result.
use super::{PreviewPixels, Settings, s};
use egui::Color32;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub struct ExecutionPanel {
    project: String,
    current: String,
    treatment: Value,
    recipes: Value,
    state: Value,
    execution: Value,
    selected_objectives: BTreeSet<String>,
    choices: BTreeMap<String, String>,
    conditions: BTreeSet<String>,
    providers: BTreeSet<String>,
    objective: String,
    candidate: String,
    parameters: Value,
    staged: Vec<String>,
    navigate: Option<String>,
    message: String,
    error: bool,
    controls: Value,
    reference_options: Value,
    reference_choices: BTreeMap<String, Value>,
    reference_assets: BTreeMap<String, (String, egui::TextureHandle)>,
}
impl ExecutionPanel {
    pub fn reset(&mut self) {
        *self = Self::default();
    }
    pub fn sync(&mut self, project: &str, current: &str) {
        if self.project != project || self.current != current {
            self.reset();
            self.project = project.into();
            self.current = current.into();
        }
    }
    pub fn take_tab(&mut self) -> Option<String> {
        self.navigate.take()
    }
    pub fn inspect(&self) -> Value {
        json!({"project":self.project,"current_version":self.current,"treatment":self.treatment,
            "recipes":self.recipes,"state":self.state,"execution":self.execution,
            "selected_objectives":self.selected_objectives,"recipe_choices":self.choices,
            "conditions":self.conditions,"provider_ids":self.providers,"objective_id":self.objective,
            "candidate_id":self.candidate,"parameters":self.parameters,"staged_versions":self.staged,
            "reference_options":self.reference_options,"reference_choices":self.reference_choices,
            "reference_asset_ids":self.reference_assets.keys().collect::<Vec<_>>(),
            "message":self.message,"error":self.error,"controls":self.controls})
    }
    pub fn aborted(&mut self, message: &str) {
        self.message = message.into();
        self.error = true;
    }
    fn request(&self, op: &str) -> Value {
        json!({"op":op,"project":self.project,"expected_version":self.current})
    }
    fn bound_request(&self, op: &str) -> Result<Value, String> {
        if s(&self.execution, "id").is_empty()
            || s(&self.execution, "source_version") != self.current
        {
            return Err("请先从当前确认方案准备执行任务".into());
        }
        if !objectives(&self.execution)
            .iter()
            .any(|o| s(o, "objective_id") == self.objective)
        {
            return Err("请选择本次任务中的目标".into());
        }
        let mut q = self.request(op);
        q["execution_id"] = json!(s(&self.execution, "id"));
        q["objective_id"] = json!(self.objective);
        Ok(q)
    }
    fn prepare_request(&self) -> Result<Value, String> {
        if self.treatment.get("confirmed").and_then(Value::as_bool) != Some(true)
            || s(&self.treatment, "source_version") != self.current
        {
            return Err("请先确认当前底图的美型方案".into());
        }
        if self.selected_objectives.is_empty() {
            return Err("请至少选择一个目标".into());
        }
        let mut selected = BTreeMap::new();
        for id in &self.selected_objectives {
            let recipe = self
                .choices
                .get(id)
                .filter(|r| !r.is_empty())
                .ok_or("请为每个目标选择配方")?;
            selected.insert(id.clone(), recipe.clone());
        }
        let mut q = self.request("execution_prepare");
        q["treatment_id"] = json!(s(&self.treatment, "id"));
        q["objective_ids"] = json!(self.selected_objectives);
        q["recipe_ids"] = json!(selected);
        q["conditions"] = json!(self.conditions);
        if !self.reference_choices.is_empty() {
            q["references"] = json!(self.reference_choices.values().collect::<Vec<_>>());
        }
        Ok(q)
    }
    fn invalidate_prepared(&mut self) {
        self.execution = Value::Null;
        self.candidate.clear();
        self.staged.clear();
        self.parameters = Value::Null;
    }
    fn submit_request(
        &self,
        settings: &Settings,
        config: &Value,
        dirty: bool,
    ) -> Result<Value, String> {
        if dirty {
            return Err("模型配置有未保存修改，请先保存配置".into());
        }
        if !(1..=2).contains(&self.providers.len()) {
            return Err("请明确选择一条或两条生成路线".into());
        }
        for id in &self.providers {
            if !config
                .get("providers")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .any(|p| {
                    s(p, "id") == id && p.get("enabled").and_then(Value::as_bool) != Some(false)
                })
            {
                return Err("所选模型已不可用，请重新加载配置并选择".into());
            }
        }
        let mut q = self.bound_request("execution_submit")?;
        q["model_root"] = json!(settings.model_root);
        q["provider_ids"] = json!(self.providers);
        Ok(q)
    }
    pub fn completed(&mut self, op: &str, response: &Value) {
        let r = response.get("result").unwrap_or(&Value::Null);
        if op == "execution_reference_options" {
            if s(r, "source_version") == self.current
                && s(r, "treatment_id") == s(&self.treatment, "id")
            {
                self.reference_options = r.clone();
                self.reference_choices.clear();
                self.invalidate_prepared();
            } else {
                self.reference_options = Value::Null;
                self.reference_choices.clear();
                self.reference_assets.clear();
            }
        }
        if op == "treatment_state" {
            if let Some(t) = r.get("selected_treatment").filter(|t| !t.is_null()) {
                if s(t, "source_version") == self.current {
                    if s(t, "id") != s(&self.treatment, "id") {
                        self.selected_objectives = objectives(t)
                            .iter()
                            .map(|o| s(o, "id").to_string())
                            .collect();
                        self.choices.clear();
                        self.execution = Value::Null;
                        self.candidate.clear();
                        self.staged.clear();
                        self.reference_options = Value::Null;
                        self.reference_choices.clear();
                        self.reference_assets.clear();
                    }
                    self.treatment = t.clone();
                } else {
                    self.treatment = Value::Null;
                }
            } else {
                self.treatment = Value::Null;
            }
        }
        if op == "execution_recipes" {
            self.recipes = r.clone();
            self.choices.clear();
            self.invalidate_prepared();
        }
        if op == "execution_state" {
            self.state = r.clone();
        }
        if let Some(e) = r
            .get("execution")
            .or_else(|| r.get("selected_execution"))
            .filter(|e| !e.is_null())
            && s(e, "source_version") == self.current
        {
            if s(e, "id") != s(&self.execution, "id") {
                self.candidate.clear();
                self.staged.clear();
            }
            self.execution = e.clone();
            if !objectives(e)
                .iter()
                .any(|o| s(o, "objective_id") == self.objective)
            {
                self.objective = objectives(e)
                    .first()
                    .map(|o| s(o, "objective_id"))
                    .unwrap_or("")
                    .into();
            }
            self.parameters = tone_parameters(&self.selected_objective());
        }
        if matches!(op, "execution_preview" | "execution_stage")
            && let Some(id) = r.pointer("/version/id").and_then(Value::as_str)
            && !self.staged.iter().any(|old| old == id)
        {
            self.staged.push(id.into());
        }
        if handles_response(op) {
            self.message = "已更新。候选只暂存，请查看完整对照后再决定采用。".into();
            self.error = false;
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
        if matches!(
            op,
            "execution_reference_options" | "execution_prepare" | "execution_state"
        ) {
            self.reference_assets.clear();
            let expected = if op == "execution_reference_options" {
                self.reference_options.get("references")
            } else {
                self.execution.get("references")
            }
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
            for (role, pixels) in assets {
                if !expected.iter().any(|reference| {
                    role == format!("reference-{}", s(reference, "id"))
                        && pixels.path == s(reference, "image_path")
                }) {
                    continue;
                }
                let texture = ctx.load_texture(
                    format!("execution-{role}"),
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
    fn selected_objective(&self) -> Value {
        objectives(&self.execution)
            .iter()
            .find(|o| s(o, "objective_id") == self.objective)
            .cloned()
            .unwrap_or(Value::Null)
    }
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        settings: &Settings,
        config: &Value,
        dirty: bool,
    ) -> Option<Value> {
        self.controls = json!({"panel_clip_rect":rect(ui.clip_rect())});
        if self.project.is_empty() || self.current.is_empty() {
            ui.label("请先打开自然美型项目。");
            return None;
        }
        let mut request = None;
        ui.strong("从已确认方案执行");
        ui.horizontal_wrapped(|ui| {
            let b = ui.button("读取当前确认方案");
            self.controls["load_treatment_rect"] = rect(b.rect);
            if b.clicked() {
                request = Some(self.request("treatment_state"));
            }
            if ui.button("查看方案与确认图").clicked() {
                self.navigate = Some("treatment".into());
            }
            let b = ui.button("读取执行与候选");
            self.controls["state_rect"] = rect(b.rect);
            if b.clicked() {
                request = Some(self.request("execution_state"));
            }
        });
        if !self.treatment.is_null() {
            ui.label(format!(
                "{} · {} · {}",
                s(&self.treatment, "id"),
                if s(&self.treatment, "style") == "highp" {
                    "高P精修"
                } else {
                    "自然美型"
                },
                if self.treatment["confirmed"] == true {
                    "已确认"
                } else {
                    "待确认"
                }
            ));
            let mut draft_changed = false;
            ui.horizontal_wrapped(|ui| {
                for c in self
                    .recipes
                    .get("conditions")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    let id = c.as_str().unwrap_or_else(|| s(c, "id"));
                    let label = if c.is_string() { id } else { s(c, "label") };
                    let mut enabled = self.conditions.contains(id);
                    let b = ui.checkbox(&mut enabled, label);
                    self.controls[format!("condition_{id}_rect")] = rect(b.rect);
                    if b.changed() {
                        if enabled {
                            self.conditions.insert(id.into());
                        } else {
                            self.conditions.remove(id);
                        }
                        self.choices.clear();
                        draft_changed = true;
                    }
                }
            });
            if draft_changed {
                self.invalidate_prepared();
            }
            let reference_section = ui.collapsing("选择实际图片审美参考", |ui| {
                ui.small("最多3张；明确借鉴项目。不同人的参考只借鉴风格。勾选云端传图后才可交给内置Image或支持的API；当前ncnn路线仅支持单图。");
                let b = ui.button("读取已确认审美库的参考图片");
                self.controls["reference_options_rect"] = rect(b.rect);
                if b.clicked() {
                    let mut q = self.request("execution_reference_options");
                    q["treatment_id"] = json!(s(&self.treatment, "id"));
                    if settings.aesthetic_profile_enabled {
                        q["profile_path"] = json!(settings.aesthetic_profile_path);
                    }
                    request = Some(q);
                }
                let options = self.reference_options.get("references").and_then(Value::as_array).cloned().unwrap_or_default();
                if self.reference_options["available"] == false { ui.label("尚未启用审美库图片参考。可继续使用通用精修。"); }
                for reference in options {
                    let id = s(&reference, "id").to_string();
                    ui.separator();
                    if let Some((path, texture)) = self.reference_assets.get(&format!("reference-{id}"))
                        && path == s(&reference, "image_path") {
                        let size = texture.size_vec2();
                        let response = ui.image((texture.id(), size * (160.0 / size.x.max(size.y)).min(1.0)));
                        self.controls[format!("reference_image_{id}_rect")] = rect(response.rect);
                    } else { ui.small("参考小图未加载，请重新读取后核对。"); }
                    let mut selected = self.reference_choices.contains_key(&id);
                    let loaded = self.reference_assets.get(&format!("reference-{id}")).is_some_and(|(path,_)|path == s(&reference,"image_path"));
                    let b = ui.add_enabled(loaded,egui::Checkbox::new(&mut selected, format!("{} · {}", s(&reference, "label"), id)));
                    self.controls[format!("reference_{id}_rect")] = rect(b.rect);
                    if b.changed() {
                        if selected { self.reference_choices.insert(id.clone(), json!({"id":id,"targets":["lighting"],"identity":"different_person","scope":"local_only"})); }
                        else { self.reference_choices.remove(&id); }
                        self.invalidate_prepared();
                    }
                    if let Some(choice) = self.reference_choices.get_mut(&id) {
                        let before = choice.clone();
                        let mut targets = choice["targets"].as_array().cloned().unwrap_or_default().into_iter().filter_map(|v| v.as_str().map(str::to_string)).collect::<BTreeSet<_>>();
                        ui.horizontal_wrapped(|ui| { for (key,label) in [("lighting","光色"),("makeup","妆感"),("shape","美型力度"),("composition","构图"),("texture","材质"),("prop_structure","道具结构")] {
                            let mut checked = targets.contains(key);
                            let response = ui.checkbox(&mut checked,label);
                            self.controls[format!("reference_target_{id}_{key}_rect")] = rect(response.rect);
                            if response.changed() { if checked { targets.insert(key.into()); } else { targets.remove(key); } }
                        }});
                        choice["targets"] = json!(targets);
                        let mut same = choice["identity"] == "same_person";
                        let response = ui.checkbox(&mut same,"参考为同一位人物（用于妆造连续性）");
                        self.controls[format!("reference_identity_{id}_rect")] = rect(response.rect);
                        if response.changed() { choice["identity"] = json!(if same {"same_person"} else {"different_person"}); }
                        let mut same_object = choice["identity"] == "same_object";
                        let response = ui.checkbox(&mut same_object,"参考为同一道具（可来自不同角度）");
                        self.controls[format!("reference_object_{id}_rect")] = rect(response.rect);
                        if response.changed() {
                            choice["identity"] = json!(if same_object {"same_object"} else {"different_person"});
                            if same_object { targets.insert("prop_structure".into()); choice["targets"] = json!(targets); }
                        }
                        let mut cloud = choice["scope"] == "cloud_allowed";
                        let b = ui.checkbox(&mut cloud,"允许将这张参考图片传给所选云端生成路线");
                        self.controls[format!("reference_cloud_{id}_rect")] = rect(b.rect);
                        if b.changed() { choice["scope"] = json!(if cloud {"cloud_allowed"} else {"local_only"}); }
                        if *choice != before { self.invalidate_prepared(); }
                    }
                }
            });
            self.controls["reference_section_rect"] = rect(reference_section.header_response.rect);
            let b = ui.button("按当前风格与条件检索配方");
            self.controls["recipes_rect"] = rect(b.rect);
            if b.clicked() {
                let mut q = self.request("execution_recipes");
                q["style"] = json!(s(&self.treatment, "style"));
                q["conditions"] = json!(self.conditions);
                request = Some(q);
            }
            for o in objectives(&self.treatment) {
                let id = s(&o, "id").to_string();
                let mut selected = self.selected_objectives.contains(&id);
                ui.separator();
                let b = ui.checkbox(&mut selected, s(&o, "label"));
                self.controls[format!("objective_{id}_rect")] = rect(b.rect);
                if b.changed() {
                    if selected {
                        self.selected_objectives.insert(id.clone());
                    } else {
                        self.selected_objectives.remove(&id);
                    }
                    self.invalidate_prepared();
                }
                ui.label(format!(
                    "允许修改：{} · 目标区域 {}",
                    s(&o, "target"),
                    o["rect"]
                ));
                ui.small(format!(
                    "关联上下文：{}　硬保护：{}",
                    o["linked"], o["protect"]
                ));
                let selected_recipe = self.choices.entry(id.clone()).or_default();
                let old_recipe = selected_recipe.clone();
                let matches = self
                    .recipes
                    .get("recipes")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter(|r| {
                        r.get("kinds")
                            .and_then(Value::as_array)
                            .is_some_and(|ks| ks.iter().any(|k| k.as_str() == Some(s(&o, "kind"))))
                    })
                    .cloned()
                    .collect::<Vec<_>>();
                let picker = egui::ComboBox::from_id_salt(("execution-recipe", &id))
                    .selected_text(
                        matches
                            .iter()
                            .find(|r| s(r, "id") == selected_recipe)
                            .map(|r| s(r, "label"))
                            .unwrap_or("请选择配方"),
                    )
                    .width(420.0)
                    .show_ui(ui, |ui| {
                        for r in &matches {
                            let b = ui.selectable_value(
                                selected_recipe,
                                s(r, "id").into(),
                                s(r, "label"),
                            );
                            self.controls[format!("recipe_option_{}_{}_rect", id, s(r, "id"))] =
                                rect(b.rect);
                        }
                    });
                self.controls[format!("recipe_{id}_rect")] = rect(picker.response.rect);
                if let Some(r) = matches.iter().find(|r| s(r, "id") == selected_recipe) {
                    ui.label(format!("选择依据：{}", s(r, "reason")));
                    ui.small(format!("执行指导：{}", s(r, "guidance")));
                    ui.small(format!("复核重点：{}", r["risks"]));
                }
                if old_recipe != *selected_recipe {
                    self.invalidate_prepared();
                }
            }
            let b = ui.add_enabled(
                self.treatment["confirmed"] == true,
                egui::Button::new("按确认范围准备执行任务"),
            );
            self.controls["prepare_rect"] = rect(b.rect);
            if b.clicked() {
                match self.prepare_request() {
                    Ok(q) => request = Some(q),
                    Err(e) => self.aborted(&e),
                }
            }
        } else {
            ui.label("先读取并确认当前底图的美型方案，再选择配方。");
        }
        if !self.execution.is_null() {
            ui.separator();
            ui.strong("任务执行与候选暂存");
            let before = self.objective.clone();
            egui::ComboBox::from_id_salt("execution-objective")
                .selected_text(
                    objectives(&self.execution)
                        .iter()
                        .find(|o| s(o, "objective_id") == self.objective)
                        .map(|o| s(o, "label"))
                        .unwrap_or("选择目标"),
                )
                .show_ui(ui, |ui| {
                    for o in objectives(&self.execution) {
                        ui.selectable_value(
                            &mut self.objective,
                            s(&o, "objective_id").into(),
                            s(&o, "label"),
                        );
                    }
                });
            if before != self.objective {
                self.candidate.clear();
                self.parameters = tone_parameters(&self.selected_objective());
            }
            let objective = self.selected_objective();
            for reference in self
                .execution
                .get("references")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let id = s(reference, "id");
                ui.label(format!(
                    "已绑定参考 {} · 借鉴 {} · {} · {}",
                    id,
                    reference["targets"],
                    s(reference, "identity"),
                    s(reference, "scope")
                ));
                if let Some((path, texture)) = self.reference_assets.get(&format!("reference-{id}"))
                    && path == s(reference, "image_path")
                {
                    let size = texture.size_vec2();
                    ui.image((texture.id(), size * (160.0 / size.x.max(size.y)).min(1.0)));
                }
            }
            ui.small(format!(
                "修改区域 {}　完整上下文 {}",
                objective["rect"], objective["context_rect"]
            ));
            ui.collapsing("查看任务提示词与保护约束", |ui| {
                ui.label(s(&objective, "prompt"));
                ui.monospace(format!("硬保护：{}", objective["protect"]));
            });
            if objective
                .pointer("/recipe/native_preview")
                .and_then(Value::as_bool)
                == Some(true)
            {
                if let Some(p) = self.parameters.as_object_mut() {
                    for (key, label, range) in [
                        ("exposure", "曝光 EV", -1.5..=1.5),
                        ("shadows", "暗部", -1.0..=1.0),
                        ("highlights", "高光", -1.0..=1.0),
                        ("contrast", "对比", -1.0..=1.0),
                        ("warmth", "冷暖", -1.0..=1.0),
                        ("tint", "绿／洋红", -1.0..=1.0),
                        ("saturation", "饱和", -1.0..=1.0),
                    ] {
                        if let Some(value) = p.get_mut(key) {
                            let mut number = value.as_f64().unwrap_or(0.0);
                            if ui
                                .add(egui::Slider::new(&mut number, range).text(label))
                                .changed()
                            {
                                *value = json!(number);
                            }
                        }
                    }
                }
                let b = ui.button("原生参数预览并暂存");
                self.controls["preview_rect"] = rect(b.rect);
                if b.clicked() {
                    match self.bound_request("execution_preview") {
                        Ok(mut q) => {
                            q["parameters"] = self.parameters.clone();
                            request = Some(q)
                        }
                        Err(e) => self.aborted(&e),
                    }
                }
            }
            ui.horizontal_wrapped(|ui| {
                if ui.button("模型配置与游戏优先").clicked() {
                    self.navigate = Some("models".into());
                }
                ui.small("勾选一条或两条已保存路线；点击提交后才开始排队。");
            });
            for provider in config
                .get("providers")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter(|p| p["enabled"] != false)
            {
                let id = s(provider, "id");
                let mut selected = self.providers.contains(id);
                let b = ui.checkbox(
                    &mut selected,
                    format!("{} · {}", s(provider, "label"), s(provider, "kind")),
                );
                self.controls[format!("provider_{id}_rect")] = rect(b.rect);
                if b.changed() {
                    if selected {
                        self.providers.insert(id.into());
                    } else {
                        self.providers.remove(id);
                    }
                }
            }
            if dirty {
                ui.colored_label(Color32::YELLOW, "模型配置尚未保存，提交已禁用。");
            }
            let b = ui.add_enabled(!dirty, egui::Button::new("明确提交所选生成路线"));
            self.controls["submit_rect"] = rect(b.rect);
            if b.clicked() {
                match self.submit_request(settings, config, dirty) {
                    Ok(q) => request = Some(q),
                    Err(e) => self.aborted(&e),
                }
            }
            let candidates = self
                .state
                .get("candidates")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter(|c| {
                    s(c, "execution_id") == s(&self.execution, "id")
                        && s(c, "objective_id") == self.objective
                })
                .cloned()
                .collect::<Vec<_>>();
            let picker = egui::ComboBox::from_id_salt("execution-candidate")
                .selected_text(if self.candidate.is_empty() {
                    "选择已完成候选"
                } else {
                    &self.candidate
                })
                .show_ui(ui, |ui| {
                    for c in &candidates {
                        let b = ui.selectable_value(
                            &mut self.candidate,
                            s(c, "id").into(),
                            format!("{} · {}", s(c, "id"), s(c, "provider_id")),
                        );
                        self.controls[format!("candidate_option_{}_rect", s(c, "id"))] =
                            rect(b.rect);
                    }
                });
            self.controls["candidate_picker_rect"] = rect(picker.response.rect);
            let b = ui.add_enabled(
                candidates.iter().any(|c| s(c, "id") == self.candidate),
                egui::Button::new("按保存蒙版回贴并暂存"),
            );
            self.controls["stage_rect"] = rect(b.rect);
            if b.clicked() {
                match self.bound_request("execution_stage") {
                    Ok(mut q) => {
                        q["candidate_id"] = json!(self.candidate);
                        request = Some(q)
                    }
                    Err(e) => self.aborted(&e),
                }
            }
            if !self.staged.is_empty() {
                let b = ui.button("查看暂存版完整叠图");
                self.controls["compare_rect"] = rect(b.rect);
                if b.clicked() {
                    self.navigate = Some("review".into());
                }
                if self.staged.len() >= 2 && ui.button("将最近候选加入完整目标评审").clicked()
                {
                    let mut q = self.request("treatment_compare");
                    q["treatment_id"] = json!(s(&self.execution, "treatment_id"));
                    q["version_ids"] =
                        json!(self.staged.iter().rev().take(4).rev().collect::<Vec<_>>());
                    self.navigate = Some("treatment".into());
                    request = Some(q);
                }
            }
            ui.small("任务、原生预览与回贴都不会自动采用为终稿。");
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
fn tone_parameters(objective: &Value) -> Value {
    if objective
        .pointer("/recipe/native_preview")
        .and_then(Value::as_bool)
        != Some(true)
    {
        return Value::Null;
    }
    let mut p = json!({"exposure":0.0,"shadows":0.0,"highlights":0.0,"contrast":0.0,"warmth":0.0,"tint":0.0,"saturation":0.0});
    if let Some(values) = objective
        .pointer("/recipe/parameters")
        .and_then(Value::as_object)
    {
        for (k, v) in values {
            p[k] = v.clone();
        }
    }
    p
}
fn objectives(value: &Value) -> Vec<Value> {
    value
        .get("objectives")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}
fn rect(r: egui::Rect) -> Value {
    json!([r.min.x, r.min.y, r.max.x, r.max.y])
}
pub fn handles_response(op: &str) -> bool {
    matches!(
        op,
        "execution_recipes"
            | "execution_reference_options"
            | "execution_prepare"
            | "execution_preview"
            | "execution_submit"
            | "execution_stage"
            | "execution_state"
    )
}

pub fn asset_paths(op: &str, response: &Value) -> Vec<(String, String)> {
    if !handles_response(op) {
        return vec![];
    }
    let r = response.get("result").unwrap_or(&Value::Null);
    let references = if op == "execution_reference_options" {
        r.get("references")
    } else {
        r.get("execution")
            .or_else(|| r.get("selected_execution"))
            .and_then(|e| e.get("references"))
    };
    references
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|item| {
            item.get("image_path")
                .and_then(Value::as_str)
                .map(|path| (format!("reference-{}", s(item, "id")), path.into()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn panel() -> ExecutionPanel {
        let mut p = ExecutionPanel::default();
        p.sync("project", "v1");
        p.treatment = json!({"id":"t1","confirmed":true,"source_version":"v1","style":"natural","objectives":[{"id":"o1","kind":"face"}]});
        p.selected_objectives.insert("o1".into());
        p.choices.insert("o1".into(), "soft-light".into());
        p.execution = json!({"id":"x1","source_version":"v1","objectives":[{"objective_id":"o1"}]});
        p.objective = "o1".into();
        p
    }
    #[test]
    fn prepare_carries_confirmed_exact_targets_and_conditions() {
        let mut p = panel();
        p.conditions.insert("dark".into());
        let q = p.prepare_request().unwrap();
        assert_eq!(q["treatment_id"], "t1");
        assert_eq!(q["objective_ids"], json!(["o1"]));
        assert_eq!(q["recipe_ids"]["o1"], "soft-light");
        assert!(q.get("prompt").is_none());
        assert!(q.get("adopt").is_none());
    }
    #[test]
    fn unconfirmed_or_old_source_cannot_prepare() {
        let mut p = panel();
        p.treatment["confirmed"] = json!(false);
        assert!(p.prepare_request().is_err());
        p.treatment["confirmed"] = json!(true);
        p.treatment["source_version"] = json!("v0");
        assert!(p.prepare_request().is_err());
    }
    #[test]
    fn project_and_version_changes_clear_candidates_and_recipes() {
        let mut p = panel();
        p.candidate = "c1".into();
        p.staged.push("v2".into());
        p.sync("project", "v3");
        assert!(p.execution.is_null());
        assert!(p.candidate.is_empty());
        assert!(p.staged.is_empty());
        assert!(p.choices.is_empty());
        p.sync("other", "v3");
        assert!(p.treatment.is_null());
    }
    #[test]
    fn explicit_routes_must_be_saved_and_configuration_clean() {
        let mut p = panel();
        let cfg =
            json!({"providers":[{"id":"local","enabled":true},{"id":"cloud","enabled":true}]});
        let settings = Settings::default();
        assert!(p.submit_request(&settings, &cfg, false).is_err());
        p.providers.insert("local".into());
        assert!(p.submit_request(&settings, &cfg, true).is_err());
        p.providers.insert("cloud".into());
        let q = p.submit_request(&settings, &cfg, false).unwrap();
        assert_eq!(q["provider_ids"], json!(["cloud", "local"]));
        assert_eq!(q["objective_id"], "o1");
        assert!(q.get("adopt").is_none());
        p.providers.insert("missing".into());
        assert!(p.submit_request(&settings, &cfg, false).is_err());
    }
    #[test]
    fn stale_execution_response_does_not_attach_to_new_source() {
        let mut p = panel();
        p.sync("project", "v9");
        p.completed(
            "execution_prepare",
            &json!({"result":{"execution":{"id":"stale","source_version":"v1","objectives":[]}}}),
        );
        assert!(p.execution.is_null());
    }
    #[test]
    fn actual_prepare_click_emits_only_the_confirmed_bounded_request() {
        let mut p = panel();
        p.execution = Value::Null;
        let ctx = egui::Context::default();
        let mut output = None;
        let mut frame = |p: &mut ExecutionPanel, events| {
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
                    output = p.ui(ui, &Settings::default(), &Value::Null, false);
                },
            );
            o.textures_delta.clear();
        };
        frame(&mut p, vec![]);
        let r = p.controls["prepare_rect"].as_array().unwrap();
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
        assert_eq!(q["op"], "execution_prepare");
        assert_eq!(q["objective_ids"], json!(["o1"]));
        assert!(q.get("provider_ids").is_none());
        assert!(p.execution.is_null());
    }
    #[test]
    fn recipe_changes_clear_old_prepared_candidates_and_partial_parameters_gain_zero_controls() {
        let mut p = panel();
        p.candidate = "c1".into();
        p.staged.push("v2".into());
        p.completed(
            "execution_recipes",
            &json!({"result":{"recipes":[],"conditions":[]}}),
        );
        assert!(p.execution.is_null());
        assert!(p.candidate.is_empty());
        assert!(p.staged.is_empty());
        let parameters = tone_parameters(
            &json!({"recipe":{"native_preview":true,"parameters":{"exposure":0.12}}}),
        );
        assert_eq!(parameters["exposure"], 0.12);
        assert_eq!(parameters["warmth"], 0.0);
        assert_eq!(parameters.as_object().unwrap().len(), 7);
        assert!(tone_parameters(&json!({"recipe":{"native_preview":false}})).is_null());
    }
    #[test]
    fn references_require_explicit_usage_identity_and_transfer_choices_and_reset_on_source_change()
    {
        let mut p = panel();
        assert!(p.prepare_request().unwrap().get("references").is_none());
        p.reference_choices.insert("r1".into(),json!({"id":"r1","targets":["lighting"],"identity":"different_person","scope":"local_only"}));
        let q = p.prepare_request().unwrap();
        assert_eq!(q["references"][0]["identity"], "different_person");
        assert_eq!(q["references"][0]["scope"], "local_only");
        p.sync("project", "v9");
        assert!(p.reference_choices.is_empty());
        assert!(p.reference_options.is_null());
    }
    #[test]
    fn options_from_another_confirmed_treatment_are_not_attached() {
        let mut p = panel();
        p.completed("execution_reference_options",&json!({"result":{"source_version":"v1","treatment_id":"t-other","references":[{"id":"r1"}]}}));
        assert!(p.reference_options.is_null());
        assert!(p.reference_choices.is_empty());
        p.completed("execution_reference_options",&json!({"result":{"source_version":"v1","treatment_id":"t1","available":true,"references":[{"id":"r1"}]}}));
        assert_eq!(p.reference_options["references"][0]["id"], "r1");
        assert!(p.reference_choices.is_empty());
        assert!(p.execution.is_null());
    }
    #[test]
    fn asynchronous_reference_assets_clear_on_failed_load_and_use_actual_task_paths() {
        let mut p = panel();
        let response = json!({"result":{"source_version":"v1","treatment_id":"t1","references":[{"id":"r1","image_path":"project/assets/real.png"}]}});
        assert_eq!(
            asset_paths("execution_reference_options", &response),
            vec![("reference-r1".into(), "project/assets/real.png".into())]
        );
        assert!(asset_paths("unrelated", &response).is_empty());
        let ctx = egui::Context::default();
        p.completed_with_assets("execution_reference_options", &response, vec![], &ctx);
        assert!(p.reference_assets.is_empty());
        assert!(p.reference_choices.is_empty());
        p.completed_with_assets("execution_reference_options",&json!({"result":{"source_version":"v0","treatment_id":"t1","references":[{"id":"stale","image_path":"stale.png"}]}}),
            vec![("reference-stale".into(),PreviewPixels {slot:0,path:"stale.png".into(),width:1,height:1,pixels:vec![0,0,0,255]})],&ctx);
        assert!(p.reference_assets.is_empty());
    }
}

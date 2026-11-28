//! Native-coordinate aesthetic plans and goal-specific candidate review.
use super::{PreviewPixels, s};
use egui::{Color32, Pos2, Rect, Sense, Stroke, TextureHandle, pos2, vec2};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

const KINDS: [(&str, &str); 9] = [
    ("face", "脸部与妆容"),
    ("body", "颈肩与身体"),
    ("hand", "手与腕袖"),
    ("cord", "衣带受力"),
    ("prop", "道具结构"),
    ("hair", "发型与头饰"),
    ("floor", "地板与背景线"),
    ("edge", "完整轮廓"),
    ("canvas", "全局光线与构图"),
];
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Tool {
    #[default]
    Objective,
    Linked,
    Protect,
    Line,
    Anchor,
}
#[derive(Clone, Serialize, Deserialize)]
struct Region {
    id: String,
    kind: String,
    label: String,
    rect: [i32; 4],
}
#[derive(Clone, Serialize, Deserialize)]
struct Objective {
    id: String,
    label: String,
    kind: String,
    target: String,
    rect: [i32; 4],
    linked: Vec<Region>,
    protect: Vec<Region>,
    acceptance: String,
}
#[derive(Clone, Serialize, Deserialize)]
struct Guide {
    id: String,
    label: String,
    objective_id: String,
    kind: String,
    points: Vec<[i32; 2]>,
}
#[derive(Clone, Copy)]
struct Transform {
    dimensions: [u32; 2],
    viewport: Rect,
}
impl Transform {
    fn rect(self) -> Rect {
        let size = vec2(
            self.dimensions[0].max(1) as f32,
            self.dimensions[1].max(1) as f32,
        );
        Rect::from_center_size(
            self.viewport.center(),
            size * (self.viewport.width() / size.x).min(self.viewport.height() / size.y),
        )
    }
    fn point(self, p: Pos2) -> Option<[i32; 2]> {
        self.rect().contains(p).then(|| self.clamp(p))
    }
    fn clamp(self, p: Pos2) -> [i32; 2] {
        let r = self.rect();
        [
            ((p.x - r.min.x) / r.width() * self.dimensions[0] as f32)
                .floor()
                .clamp(0.0, self.dimensions[0].saturating_sub(1) as f32) as i32,
            ((p.y - r.min.y) / r.height() * self.dimensions[1] as f32)
                .floor()
                .clamp(0.0, self.dimensions[1].saturating_sub(1) as f32) as i32,
        ]
    }
    fn screen(self, p: [i32; 2]) -> Pos2 {
        let r = self.rect();
        r.min
            + vec2(
                p[0] as f32 / self.dimensions[0].max(1) as f32 * r.width(),
                p[1] as f32 / self.dimensions[1].max(1) as f32 * r.height(),
            )
    }
}
pub struct TreatmentPanel {
    project: String,
    current: String,
    dimensions: [u32; 2],
    current_dimensions: [u32; 2],
    texture: Option<TextureHandle>,
    style: String,
    view: String,
    objectives: Vec<Objective>,
    guides: Vec<Guide>,
    index: usize,
    next_id: u64,
    kind: String,
    label: String,
    tool: Tool,
    start: Option<[i32; 2]>,
    treatment: Value,
    state: Value,
    comparison: Value,
    selected_versions: Vec<String>,
    candidate: String,
    evidence_index: usize,
    benefit: String,
    details: String,
    benefit_note: String,
    details_note: String,
    issue_location: bool,
    issue_rect: [i32; 4],
    selected_issue: String,
    issue_options: Vec<Value>,
    seen: BTreeSet<(String, bool)>,
    ack: BTreeSet<String>,
    assets: BTreeMap<String, (String, TextureHandle)>,
    show_before: bool,
    message: String,
    error: bool,
    controls: Value,
    repair: Value,
    navigate: Option<String>,
    scroll_to_top: bool,
    whole_frame_draft: Option<(String, String, String)>,
}
impl Default for TreatmentPanel {
    fn default() -> Self {
        Self {
            project: String::new(),
            current: String::new(),
            dimensions: [1, 1],
            current_dimensions: [1, 1],
            texture: None,
            style: "natural".into(),
            view: "design".into(),
            objectives: vec![],
            guides: vec![],
            index: 0,
            next_id: 1,
            kind: "face".into(),
            label: String::new(),
            tool: Tool::Objective,
            start: None,
            treatment: Value::Null,
            state: Value::Null,
            comparison: Value::Null,
            selected_versions: vec![],
            candidate: String::new(),
            evidence_index: 0,
            benefit: "uninspected".into(),
            details: "uninspected".into(),
            benefit_note: String::new(),
            details_note: String::new(),
            issue_location: false,
            issue_rect: [0, 0, 1, 1],
            selected_issue: String::new(),
            issue_options: vec![],
            seen: BTreeSet::new(),
            ack: BTreeSet::new(),
            assets: BTreeMap::new(),
            show_before: false,
            message: String::new(),
            error: false,
            controls: json!({}),
            repair: Value::Null,
            navigate: None,
            scroll_to_top: false,
            whole_frame_draft: None,
        }
    }
}
impl TreatmentPanel {
    pub fn reset(&mut self) {
        *self = Self::default();
    }
    pub fn sync(
        &mut self,
        project: &str,
        current: &str,
        dimensions: [u32; 2],
        texture: Option<&TextureHandle>,
    ) {
        if self.project != project {
            self.reset();
            self.project = project.into();
        }
        if self.current != current {
            self.current = current.into();
            self.whole_frame_draft = None;
            self.start = None;
            self.texture = None;
            if self.treatment.is_null() {
                self.objectives.clear();
                self.guides.clear();
                self.assets.clear();
                self.texture = None;
            }
        }
        self.current_dimensions = dimensions;
        if let Some(t) = texture {
            self.texture = Some(t.clone());
        }
        if self.treatment.is_null() {
            self.dimensions = dimensions;
            if let Some(t) = texture {
                self.texture = Some(t.clone());
            }
        }
    }
    pub fn is_comparison(&self) -> bool {
        (self.view == "plan" && !self.treatment.is_null())
            || (self.view == "review" && !self.comparison.is_null())
    }
    pub fn take_tab(&mut self) -> Option<String> {
        self.navigate.take()
    }
    pub fn take_scroll_to_top(&mut self) -> bool {
        std::mem::take(&mut self.scroll_to_top)
    }
    pub fn inspect(&self) -> Value {
        json!({"project":self.project,"current_version":self.current,"dimensions":self.dimensions,"view":self.view,"style":self.style,"objectives":self.objectives,"guides":self.guides,"selected_objective":self.index,"tool":match self.tool{Tool::Objective=>"objective",Tool::Linked=>"linked",Tool::Protect=>"protect",Tool::Line=>"line",Tool::Anchor=>"anchor"},"treatment":self.treatment,"comparison":self.comparison,"state":self.state,"selected_versions":self.selected_versions,"candidate":self.candidate,"evidence_index":self.evidence_index,"benefit":self.benefit,"details":self.details,"issue_location":self.issue_location,"issue_rect":self.issue_rect,"selected_issue":self.selected_issue,"issue_options":self.issue_options,"observed_assets":self.ack,"show_before":self.show_before,"repair":self.repair,"message":self.message,"error":self.error,"controls":self.controls,"assets":self.assets.iter().map(|(role,(path,_))|json!({"role":role,"path":path})).collect::<Vec<_>>()})
    }
    fn request(&self, op: &str) -> Value {
        json!({"op":op,"project":self.project,"expected_version":self.current})
    }
    fn prepare_request(&self, profile: Option<&str>) -> Result<Value, String> {
        if self.objectives.is_empty() {
            return Err("请先在图片上框选目标".into());
        }
        if self
            .objectives
            .iter()
            .any(|o| o.target.trim().chars().count() < 8 || o.acceptance.trim().chars().count() < 8)
        {
            return Err("每个目标需填写至少 8 个字的改善方向和验收依据".into());
        }
        if self.objectives.iter().any(|o| {
            matches!(o.kind.as_str(), "face" | "body" | "hand" | "cord" | "prop")
                && o.linked.is_empty()
        }) {
            return Err("请给人物或道具目标框出完整关联区域，再生成确认图".into());
        }
        let mut q = self.request("treatment_prepare");
        q["style"] = json!(self.style);
        q["objectives"] = json!(self.objectives);
        q["guides"] = json!(self.guides);
        if let Some((project, base, sha))=&self.whole_frame_draft {
            if project!=&self.project || base!=&self.current {return Err("草稿来源已变化；请重新核对当前图片。".into());}
            q["require_no_existing_plan"]=json!(true);
            q["expected_source_sha256"]=json!(sha);
        } else if let Some(path) = profile.filter(|s| !s.is_empty()) {
            q["profile_path"] = json!(path);
        }
        Ok(q)
    }
    fn draft(&self) -> Value {
        json!({"style":self.style,"objectives":self.objectives,"guides":self.guides})
    }
    pub(crate) fn shortcut_draft_matches(&self, request:&Value) -> bool {
        self.whole_frame_draft.as_ref().is_some_and(|(p,b,sha)| p==s(request,"project") && b==s(request,"expected_version") && sha==s(request,"expected_source_sha256"))
            && self.project==s(request,"project") && self.current==s(request,"expected_version")
            && self.start.is_none()
            && self.draft()==json!({"style":request["style"],"objectives":request["objectives"],"guides":request["guides"]})
    }
    fn whole_frame_seed(&self,status:&Value, scope_ready:bool) -> Result<(u32,u32,String),String> {
        if !scope_ready || self.texture.is_none() {return Err("请先打开当前母版并刷新图片。".into());}
        if !self.treatment.is_null() || !self.objectives.is_empty() || !self.guides.is_empty() || self.start.is_some()
            || !self.label.trim().is_empty() || self.style!="natural" || self.kind!="face" || self.tool!=Tool::Objective {
            return Err("已有方案或正在编辑草稿，请沿用当前方案流程。".into());
        }
        if status["plans"].as_array().is_none_or(|a|!a.is_empty()) || status["treatments"].as_array().is_none_or(|a|!a.is_empty()) {
            return Err("项目已有方案，请沿用现有方案流程。".into());
        }
        let image=status["versions"].as_array().and_then(|a|a.iter().find(|v|s(v,"id")==self.current)).map(|v|&v["image"]).ok_or("当前母版信息不可用。")?;
        let width=image["width"].as_u64().filter(|n|*n>0 && *n<=32768).ok_or("当前母版尺寸不可用。")? as u32;
        let height=image["height"].as_u64().filter(|n|*n>0 && *n<=32768).ok_or("当前母版尺寸不可用。")? as u32;
        if u64::from(width)*u64::from(height)>24_000_000 {return Err("全图光色快捷流程暂限 2400 万像素；请沿用常规方案流程。".into());}
        let sha=s(image,"sha256");
        if [width,height]!=self.current_dimensions || [width,height]!=self.dimensions || super::quality::plan_authority(status,&self.project,&self.current,sha).is_none() {
            return Err("当前母版来源或方案状态不可核验，请刷新项目。".into());
        }
        Ok((width,height,sha.into()))
    }
    fn seed_whole_frame(&mut self, seed:(u32,u32,String)) {
        self.objectives.push(Objective{id:format!("region-{}",self.next_id),label:"全图光色".into(),kind:"canvas".into(),
            target:"根据本图调整全图光色与氛围".into(),rect:[0,0,seed.0 as i32,seed.1 as i32],linked:vec![],protect:vec![],
            acceptance:"看图检查光色与细节，按需框选硬保护".into()});
        self.next_id+=1;self.index=0;self.whole_frame_draft=Some((self.project.clone(),self.current.clone(),seed.2));
        self.message="已建立全图光色草稿；保护区尚未设置，请看图后按需框选，再生成确认图。".into();self.error=false;
    }
    #[cfg(test)]
    pub(crate) fn test_seed_whole_frame(&mut self,status:&Value) -> Value {
        let seed=self.whole_frame_seed(status,true).unwrap();self.seed_whole_frame(seed);self.prepare_request(None).unwrap()
    }
    #[cfg(test)]
    pub(crate) fn test_edit_shortcut_target(&mut self, value:&str) {self.objectives[0].target=value.into();}
    #[cfg(test)]
    pub(crate) fn test_begin_shortcut_drag(&mut self) {self.start=Some([2,3]);}
    fn invalidate_draft(&mut self) {
        self.treatment = Value::Null;
        self.comparison = Value::Null;
        self.seen.clear();
        self.ack.clear();
        self.assets.clear();
        self.repair = Value::Null;
        self.issue_location = false;
        self.selected_issue.clear();
        self.issue_options.clear();
        self.selected_versions.clear();
        if self.state.is_object() {
            self.state["eligible_versions"] = json!([]);
        }
        self.view = "design".into();
        self.dimensions = self.current_dimensions;
    }
    pub fn aborted(&mut self, message: &str) {
        self.message = message.into();
        self.error = true;
    }
    fn load_treatment(&mut self, t: &Value) {
        self.whole_frame_draft=None;
        if s(&self.treatment, "id") != s(t, "id") {
            self.scroll_to_top = true;
        }
        self.treatment = t.clone();
        self.style = s(t, "style").into();
        self.objectives = serde_json::from_value(t["objectives"].clone()).unwrap_or_default();
        self.guides = serde_json::from_value(t["guides"].clone()).unwrap_or_default();
        self.index = self.index.min(self.objectives.len().saturating_sub(1));
        self.next_id = self
            .objectives
            .iter()
            .flat_map(|o| {
                std::iter::once(o.id.as_str())
                    .chain(o.linked.iter().map(|r| r.id.as_str()))
                    .chain(o.protect.iter().map(|r| r.id.as_str()))
            })
            .chain(self.guides.iter().map(|g| g.id.as_str()))
            .filter_map(|id| id.rsplit('-').next().and_then(|s| s.parse::<u64>().ok()))
            .max()
            .unwrap_or(0)
            + 1;
        if let Some(size) = t
            .get("source_size")
            .or_else(|| t.get("native_size"))
            .and_then(Value::as_array)
            .filter(|v| v.len() == 2)
        {
            self.dimensions = [
                size[0].as_u64().unwrap_or(1) as u32,
                size[1].as_u64().unwrap_or(1) as u32,
            ];
        }
    }
    fn load_comparison(&mut self, c: &Value, selected: Option<&str>) {
        let changed = s(&self.comparison, "id") != s(c, "id");
        self.comparison = c.clone();
        if changed {
            self.scroll_to_top = true;
            self.seen.clear();
            self.ack.clear();
            self.evidence_index = 0;
            self.show_before = false;
            self.assets.retain(|role, _| !role.starts_with("review-"));
        }
        let ids = c
            .get("version_ids")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if let Some(id) = selected.filter(|id| ids.iter().any(|v| v.as_str() == Some(id))) {
            self.candidate = id.into();
        } else if !ids.iter().any(|v| v.as_str() == Some(&self.candidate)) {
            self.candidate = ids.first().and_then(Value::as_str).unwrap_or("").into();
        }
        self.restore_observation();
    }
    fn restore_observation(&mut self) {
        self.benefit = "uninspected".into();
        self.details = "uninspected".into();
        self.benefit_note.clear();
        self.details_note.clear();
        self.issue_location = false;
        self.selected_issue.clear();
        self.issue_rect = self
            .objectives
            .get(self.index)
            .map(|o| o.rect)
            .unwrap_or([0, 0, 1, 1]);
        let id = self
            .objectives
            .get(self.index)
            .map(|o| o.id.as_str())
            .unwrap_or("");
        if let Some(o) = self
            .comparison
            .get("observations")
            .and_then(Value::as_array)
            .and_then(|v| {
                v.iter()
                    .rev()
                    .find(|o| s(o, "version_id") == self.candidate && s(o, "objective_id") == id)
            })
        {
            self.benefit = s(o, "benefit").into();
            self.details = s(o, "details").into();
            self.benefit_note = s(o, "benefit_note").into();
            self.details_note = s(o, "details_note").into();
        }
    }
    pub fn completed(
        &mut self,
        op: &str,
        response: &Value,
        assets: Vec<(String, PreviewPixels)>,
        ctx: &egui::Context,
    ) {
        self.message.clear();
        self.error = false;
        let r = response.get("result").unwrap_or(&Value::Null);
        if let Some(t) = r.get("treatment") {
            if s(&self.treatment, "id") != s(t, "id") {
                self.scroll_to_top = true;
            }
            self.load_treatment(t);
            self.view = "plan".into();
            self.show_before = false;
        }
        if op == "treatment_state" {
            self.state = r.clone();
            self.selected_versions.retain(|id| {
                r.get("eligible_versions")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .any(|v| {
                        s(v, "id") == id && v.get("eligible").and_then(Value::as_bool) == Some(true)
                    })
            });
            if let Some(t) = r.get("selected_treatment").filter(|v| !v.is_null()) {
                if s(&self.treatment, "id") != s(t, "id") {
                    self.comparison = Value::Null;
                    self.seen.clear();
                    self.ack.clear();
                    self.selected_versions.clear();
                }
                self.load_treatment(t);
                self.view = "plan".into();
            }
            if let Some(c) = r.get("selected_comparison").filter(|v| !v.is_null()) {
                self.load_comparison(c, r.get("selected_version_id").and_then(Value::as_str));
                self.view = "review".into();
            } else {
                self.comparison = Value::Null;
                self.seen.clear();
                self.ack.clear();
            }
        }
        if let Some(c) = r.get("comparison") {
            self.load_comparison(c, None);
            self.view = "review".into();
        }
        if op == "treatment_record" {
            self.selected_issue = r
                .get("issue_ids")
                .and_then(Value::as_array)
                .and_then(|ids| ids.last())
                .and_then(Value::as_str)
                .unwrap_or("")
                .into();
        }
        if op == "treatment_repair" {
            self.repair = r.clone();
            self.message = "局部返修任务已准备，可进入局部回贴。".into();
        }
        let new_roles = assets
            .iter()
            .map(|(role, _)| role.clone())
            .collect::<BTreeSet<_>>();
        if new_roles.iter().any(|r| r.starts_with("review-")) {
            self.assets
                .retain(|role, _| !role.starts_with("review-") || new_roles.contains(role));
        }
        if new_roles.iter().any(|r| r.starts_with("plan-")) {
            self.assets
                .retain(|role, _| !role.starts_with("plan-") || new_roles.contains(role));
        }
        for (role, p) in assets {
            let texture = self
                .assets
                .values()
                .find(|(path, _)| path == &p.path)
                .map(|(_, t)| t.clone())
                .unwrap_or_else(|| {
                    ctx.load_texture(
                        format!("natural-shaping-treatment-{role}"),
                        egui::ColorImage::from_rgba_unmultiplied([p.width, p.height], &p.pixels),
                        egui::TextureOptions::LINEAR,
                    )
                });
            self.assets.insert(role, (p.path, texture));
        }
    }
    fn evidence(&self) -> Vec<Value> {
        let objective_id = self.objectives.get(self.index).map(|o| o.id.as_str());
        self.comparison
            .get("evidence")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter(|e| s(e, "version_id") == self.candidate)
            .filter(|e| s(e, "view") == "whole" || Some(s(e, "objective_id")) == objective_id)
            .collect()
    }
    fn record_request(&self) -> Result<Value, String> {
        let goal = self
            .objectives
            .get(self.index)
            .ok_or("请选择要评审的目标")?;
        if self.benefit != "uninspected" && self.benefit_note.trim().chars().count() < 8 {
            return Err("请具体描述至少 8 个字的改善或不足".into());
        }
        if self.details != "uninspected" && self.details_note.trim().chars().count() < 8 {
            return Err("请具体描述至少 8 个字的结构与细节观察".into());
        }
        if self.benefit != "uninspected" || self.details != "uninspected" {
            let mut comparisons = vec!["baseline"];
            if self
                .comparison
                .pointer("/repair/objective_id")
                .and_then(Value::as_str)
                == Some(&goal.id)
            {
                comparisons.push("repair");
            }
            for comparison in comparisons {
                let viewed = self
                    .evidence()
                    .into_iter()
                    .filter(|e| {
                        self.ack.contains(s(e, "id"))
                            && s(e, "comparison") == comparison
                            && (s(e, "objective_id") == goal.id || s(e, "view") == "whole")
                    })
                    .map(|e| s(&e, "view").to_string())
                    .collect::<BTreeSet<_>>();
                let mut required = vec!["whole", "native", "context"];
                if self
                    .comparison
                    .pointer("/repair/objective_id")
                    .and_then(Value::as_str)
                    == Some(&goal.id)
                {
                    required.extend(["issue_native", "issue_context"]);
                }
                if required.iter().any(|view| !viewed.contains(*view)) {
                    return Err(format!(
                        "请先查看并确认{}的整体、原尺寸细节、关联区域和已列出的实际问题位置",
                        if comparison == "repair" {
                            "修复前后"
                        } else {
                            "稳定基线对照"
                        }
                    ));
                }
            }
        }
        let mut q = self.request("treatment_record");
        q["comparison_id"] = json!(s(&self.comparison, "id"));
        q["reviewer"] = json!("user");
        q["observed_assets"] = json!(self.ack);
        q["observations"] = json!([{"version_id":self.candidate,"objective_id":goal.id,"benefit":self.benefit,"details":self.details,"benefit_note":self.benefit_note,"details_note":self.details_note,"evidence_ids":self.ack}]);
        if self.issue_location {
            if !matches!(self.benefit.as_str(), "unchanged" | "worse") && self.details != "failed" {
                return Err("问题位置仅用于改善不足、变差或需返修的目标".into());
            }
            let [x, y, w, h] = self.issue_rect;
            if x < 0
                || y < 0
                || w < 1
                || h < 1
                || i64::from(x) + i64::from(w) > i64::from(self.dimensions[0])
                || i64::from(y) + i64::from(h) > i64::from(self.dimensions[1])
            {
                return Err("问题位置需在当前候选画幅内，宽高至少 1 px".into());
            }
            q["observations"][0]["issue_rect"] = json!(self.issue_rect);
        }
        Ok(q)
    }
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        status: &Value,
        viewport_height: f32,
        content_top: f32,
        profile: Option<&str>,
        shortcut_scope_ready: bool,
    ) -> Option<Value> {
        self.controls = json!({});
        if self.project.is_empty() || self.current.is_empty() {
            ui.label("请先创建或打开自然美型项目。");
            return None;
        }
        let original = self.draft();
        let mut request = None;
        ui.horizontal_wrapped(|ui| {
            let b = ui.selectable_value(&mut self.view, "design".into(), "编辑美型方案");
            self.controls["design_tab_rect"] = rect_value(b.rect);
            if !self.treatment.is_null() {
                let b = ui.selectable_value(&mut self.view, "plan".into(), "查看确认图");
                self.controls["plan_tab_rect"] = rect_value(b.rect);
            }
            if !self.comparison.is_null() {
                let b = ui.selectable_value(&mut self.view, "review".into(), "候选目标评审");
                self.controls["review_tab_rect"] = rect_value(b.rect);
            }
            let b = ui.button("读取方案与候选");
            self.controls["state_button_rect"] = rect_value(b.rect);
            if b.clicked() {
                request = Some(self.request("treatment_state"));
            }
            let b = ui.add_enabled(
                self.treatment["confirmed"] == true,
                egui::Button::new("按确认方案执行"),
            );
            self.controls["execution_tab_rect"] = rect_value(b.rect);
            if b.clicked() {
                self.navigate = Some("execution".into());
                request = Some(self.request("treatment_state"));
            }
        });
        if self.view == "design" {
            if !self.treatment.is_null() && s(&self.treatment, "source_version") != self.current {
                ui.label("这份方案使用原来的稳定底图；可继续查看和评审已有候选。");
                if ui.button("从当前版本另建方案").clicked() {
                    self.objectives.clear();
                    self.guides.clear();
                    self.invalidate_draft();
                    request = Some(self.request("status"));
                }
            } else {
                self.design_ui(ui, &mut request, viewport_height, content_top, profile, status, shortcut_scope_ready);
            }
        } else if self.view == "plan" {
            self.plan_ui(ui, &mut request);
        } else {
            self.review_ui(ui, &mut request, status);
        }
        self.history_ui(ui, &mut request);
        if !self.message.is_empty() {
            ui.colored_label(
                if self.error {
                    Color32::LIGHT_RED
                } else {
                    Color32::LIGHT_GREEN
                },
                &self.message,
            );
        }
        if self.draft() != original {
            self.invalidate_draft();
        }
        request
    }
    fn history_ui(&mut self, ui: &mut egui::Ui, request: &mut Option<Value>) {
        if self
            .state
            .get("treatments")
            .and_then(Value::as_array)
            .is_none_or(Vec::is_empty)
        {
            return;
        }
        egui::CollapsingHeader::new("已保存的方案与评审").show(ui, |ui| {
            let mut selected = s(&self.treatment, "id").to_string();
            let old = selected.clone();
            egui::ComboBox::from_id_salt("treatment-history")
                .selected_text(if selected.is_empty() {
                    "选择方案"
                } else {
                    &selected
                })
                .show_ui(ui, |ui| {
                    for t in self
                        .state
                        .get("treatments")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                    {
                        let id = s(t, "id");
                        ui.selectable_value(
                            &mut selected,
                            id.into(),
                            format!("{} · {}", s(t, "label"), id),
                        );
                    }
                });
            if selected != old {
                let mut q = self.request("treatment_state");
                q["treatment_id"] = json!(selected);
                *request = Some(q);
            }
            let mut comparison = s(&self.comparison, "id").to_string();
            let old = comparison.clone();
            egui::ComboBox::from_id_salt("treatment-comparison-history")
                .selected_text(if comparison.is_empty() {
                    "选择评审"
                } else {
                    &comparison
                })
                .show_ui(ui, |ui| {
                    for c in self
                        .state
                        .get("comparisons")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter(|c| s(c, "treatment_id") == selected)
                    {
                        let id = s(c, "id");
                        ui.selectable_value(
                            &mut comparison,
                            id.into(),
                            format!(
                                "{} · {}",
                                if c.get("repair").and_then(Value::as_bool) == Some(true) {
                                    "修复复查"
                                } else {
                                    "候选评审"
                                },
                                id
                            ),
                        );
                    }
                });
            if comparison != old {
                let mut q = self.request("treatment_state");
                q["treatment_id"] = json!(selected);
                q["comparison_id"] = json!(comparison);
                *request = Some(q);
            }
        });
    }
    fn design_ui(
        &mut self,
        ui: &mut egui::Ui,
        request: &mut Option<Value>,
        viewport_height: f32,
        content_top: f32,
        profile: Option<&str>,
        status: &Value,
        shortcut_scope_ready: bool,
    ) {
        let seed=self.whole_frame_seed(status,shortcut_scope_ready);
        let b=ui.add_enabled(seed.is_ok(),egui::Button::new("准备全图光色方案"));
        self.controls["whole_frame_seed_rect"]=rect_value(b.rect);
        if b.clicked() && let Ok(seed)=seed.as_ref() {self.seed_whole_frame(seed.clone());}
        ui.small("新建全图光色草稿；不会自动保护、确认或修图。请看本图并按需框选硬保护，再生成确认图。");
        if let Err(reason)=seed {ui.small(reason);}
        ui.horizontal_wrapped(|ui| {
            let picker = egui::ComboBox::from_id_salt("treatment-style")
                .selected_text(if self.style == "highp" {
                    "高P精修"
                } else {
                    "自然美型"
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.style, "natural".into(), "自然美型");
                    ui.selectable_value(&mut self.style, "highp".into(), "高P精修");
                });
            self.controls["style_picker_rect"] = rect_value(picker.response.rect);
            for (tool, label, key) in [
                (Tool::Objective, "框选目标", "objective_tool_rect"),
                (Tool::Linked, "框选关联", "linked_tool_rect"),
                (Tool::Protect, "框选硬保护", "protect_tool_rect"),
                (Tool::Line, "画辅助线", "line_tool_rect"),
                (Tool::Anchor, "标记锚点", "anchor_tool_rect"),
            ] {
                let b = ui.selectable_value(&mut self.tool, tool, label);
                self.controls[key] = rect_value(b.rect);
            }
        });
        ui.horizontal_wrapped(|ui| {
            let picker = egui::ComboBox::from_id_salt("treatment-kind")
                .selected_text(kind_label(&self.kind))
                .show_ui(ui, |ui| {
                    for (k, l) in KINDS {
                        ui.selectable_value(&mut self.kind, k.into(), l);
                    }
                });
            self.controls["kind_picker_rect"] = rect_value(picker.response.rect);
            let field = ui.add(
                egui::TextEdit::singleline(&mut self.label)
                    .desired_width(190.0)
                    .hint_text("区域／辅助线名称"),
            );
            self.controls["label_field_rect"] = rect_value(field.rect);
            if ui.button("撤回辅助线").clicked() {
                self.guides.pop();
            }
            if ui.button("删除所选目标").clicked() && !self.objectives.is_empty() {
                let removed = self.objectives.remove(self.index);
                self.guides.retain(|g| g.objective_id != removed.id);
                self.index = self.index.min(self.objectives.len().saturating_sub(1));
            }
        });
        self.objective_picker(ui);
        if let Some(goal) = self.objectives.get_mut(self.index) {
            ui.horizontal(|ui| {
                ui.label("目标名称");
                ui.add(egui::TextEdit::singleline(&mut goal.label).desired_width(210.0));
                ui.label("希望改善");
                let b = ui.add(
                    egui::TextEdit::singleline(&mut goal.target)
                        .desired_width(360.0)
                        .hint_text("例如整体下颌更利落，颈肩保持自然"),
                );
                self.controls["target_field_rect"] = rect_value(b.rect);
            });
            ui.horizontal(|ui| {
                ui.label("验收依据");
                let b = ui.add(
                    egui::TextEdit::singleline(&mut goal.acceptance)
                        .desired_width(650.0)
                        .hint_text("例如完整脸型协调，眼妆唇妆保留，头颈连接无压缩"),
                );
                self.controls["acceptance_field_rect"] = rect_value(b.rect);
            });
            ui.small(format!(
                "关联 {} 处 · 硬保护 {} 处（保护区像素保持原样）",
                goal.linked.len(),
                goal.protect.len()
            ));
            ui.horizontal(|ui| {
                if ui.button("撤回关联框").clicked() {
                    goal.linked.pop();
                }
                if ui.button("撤回保护框").clicked() {
                    goal.protect.pop();
                }
            });
        } else {
            ui.small("先在照片上框出目标，再填写希望改善和验收依据；关联框标完整连接，硬保护框标不可改部分。");
        }
        let b = ui.add_enabled(
            !self.objectives.is_empty(),
            egui::Button::new("生成美型确认图"),
        );
        self.controls["prepare_button_rect"] = rect_value(b.rect);
        if b.clicked() {
            match self.prepare_request(profile) {
                Ok(q) => *request = Some(q),
                Err(e) => self.aborted(&e),
            }
        }
        self.canvas(ui, viewport_height, content_top);
    }
    fn objective_picker(&mut self, ui: &mut egui::Ui) {
        let old = self.index;
        let picker = egui::ComboBox::from_id_salt("treatment-objective")
            .selected_text(
                self.objectives
                    .get(self.index)
                    .map(|o| o.label.as_str())
                    .unwrap_or("选择目标"),
            )
            .show_ui(ui, |ui| {
                for (i, o) in self.objectives.iter().enumerate() {
                    ui.selectable_value(&mut self.index, i, &o.label);
                }
            });
        self.controls["objective_picker_rect"] = rect_value(picker.response.rect);
        if self.index != old {
            self.restore_observation();
            self.evidence_index = 0;
            self.show_before = false;
        }
    }
    fn canvas(&mut self, ui: &mut egui::Ui, viewport_height: f32, content_top: f32) {
        let above = (ui.cursor().top() - content_top).max(0.0);
        let height = (viewport_height - above - 40.0).clamp(80.0, 470.0);
        let (response, painter) = ui.allocate_painter(
            vec2(ui.available_width().max(120.0), height),
            Sense::click_and_drag(),
        );
        self.controls["canvas_rect"] = rect_value(response.rect);
        painter.rect_filled(response.rect, 3.0, Color32::from_gray(20));
        let t = Transform {
            dimensions: self.dimensions,
            viewport: response.rect,
        };
        self.controls["image_rect"] = rect_value(t.rect());
        let source_role = format!("plan-{}-source", s(&self.treatment, "id"));
        let texture = self
            .assets
            .get(&source_role)
            .map(|(_, t)| t)
            .or(self.texture.as_ref());
        let Some(texture) = texture else {
            painter.text(
                response.rect.center(),
                egui::Align2::CENTER_CENTER,
                "请刷新项目载入当前图片",
                egui::FontId::proportional(14.0),
                Color32::WHITE,
            );
            return;
        };
        painter.image(
            texture.id(),
            t.rect(),
            Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
            Color32::WHITE,
        );
        if self.tool == Tool::Anchor && response.clicked() {
            if let Some(p) = response.interact_pointer_pos().and_then(|p| t.point(p)) {
                self.add_guide(vec![p]);
            }
        } else {
            if response.drag_started() {
                self.start = ui
                    .input(|i| i.pointer.press_origin())
                    .and_then(|p| t.point(p));
            }
            if response.drag_stopped()
                && let (Some(a), Some(p)) = (self.start.take(), response.interact_pointer_pos())
            {
                let b = t.clamp(p);
                if self.tool == Tool::Line {
                    if a != b {
                        self.add_guide(vec![a, b]);
                    }
                } else {
                    let rect = [
                        a[0].min(b[0]),
                        a[1].min(b[1]),
                        (a[0] - b[0]).abs(),
                        (a[1] - b[1]).abs(),
                    ];
                    if rect[2] > 1 && rect[3] > 1 {
                        self.add_region(rect);
                    }
                }
            }
        }
        for (i, o) in self.objectives.iter().enumerate() {
            draw_region(
                &painter,
                t,
                &o.rect,
                &o.label,
                if i == self.index {
                    Color32::LIGHT_BLUE
                } else {
                    Color32::from_rgb(85, 130, 180)
                },
            );
            for r in &o.linked {
                draw_region(&painter, t, &r.rect, &r.label, Color32::GOLD);
            }
            for r in &o.protect {
                draw_region(&painter, t, &r.rect, &r.label, Color32::LIGHT_RED);
            }
        }
        for g in &self.guides {
            if g.points.len() == 1 {
                painter.circle_stroke(
                    t.screen(g.points[0]),
                    5.0,
                    Stroke::new(2.0, Color32::LIGHT_GREEN),
                );
            } else {
                for pair in g.points.windows(2) {
                    painter.line_segment(
                        [t.screen(pair[0]), t.screen(pair[1])],
                        Stroke::new(2.0, Color32::LIGHT_GREEN),
                    );
                }
            }
        }
    }
    fn add_region(&mut self, rect: [i32; 4]) {
        let id = format!("region-{}", self.next_id);
        self.next_id += 1;
        let label = if self.label.trim().is_empty() {
            kind_label(&self.kind).into()
        } else {
            self.label.trim().into()
        };
        if self.tool == Tool::Objective {
            if self.objectives.len() >= 4 {
                self.aborted("每个方案最多 4 个明确目标，请合并同类目标或拆成下一轮");
                return;
            }
            self.objectives.push(Objective {
                id,
                label,
                kind: self.kind.clone(),
                target: String::new(),
                rect,
                linked: vec![],
                protect: vec![],
                acceptance: String::new(),
            });
            self.index = self.objectives.len() - 1;
        } else if let Some(o) = self.objectives.get_mut(self.index) {
            let r = Region {
                id,
                kind: self.kind.clone(),
                label,
                rect,
            };
            let target = if self.tool == Tool::Protect {
                &mut o.protect
            } else {
                &mut o.linked
            };
            if target.len() < 3 {
                target.push(r);
            } else {
                self.aborted("每个目标最多 3 个关联框和 3 个保护框");
            }
        }
    }
    fn add_guide(&mut self, points: Vec<[i32; 2]>) {
        if self.guides.len() >= 16 {
            self.aborted("辅助线和锚点最多 16 项");
            return;
        }
        if let Some(o) = self.objectives.get(self.index) {
            self.guides.push(Guide {
                id: format!("guide-{}", self.next_id),
                label: if self.label.trim().is_empty() {
                    "比例与轴线参考".into()
                } else {
                    self.label.trim().into()
                },
                objective_id: o.id.clone(),
                kind: if points.len() == 1 { "anchor" } else { "line" }.into(),
                points,
            });
            self.next_id += 1;
        }
    }
    fn plan_ui(&mut self, ui: &mut egui::Ui, request: &mut Option<Value>) {
        if self.objectives.iter().all(|o|o.protect.is_empty()) {
            ui.colored_label(Color32::YELLOW,"本方案尚未设置硬保护；请查看本图，按需返回编辑并框选保护区，再决定是否确认。");
        }
        ui.horizontal_wrapped(|ui| {
            ui.strong(
                if self.treatment.get("confirmed").and_then(Value::as_bool) == Some(true) {
                    "方案已确认"
                } else {
                    "美型确认图 · 待确认"
                },
            );
            let b = ui.add_enabled(
                self.treatment.get("confirmed").and_then(Value::as_bool) != Some(true),
                egui::Button::new("确认此方案"),
            );
            self.controls["confirm_button_rect"] = rect_value(b.rect);
            if b.clicked() {
                let mut q = self.request("treatment_confirm");
                q["treatment_id"] = json!(s(&self.treatment, "id"));
                *request = Some(q);
            }
            let b = ui.button("刷新同基线候选");
            self.controls["eligible_button_rect"] = rect_value(b.rect);
            if b.clicked() {
                let mut q = self.request("treatment_state");
                q["treatment_id"] = json!(s(&self.treatment, "id"));
                *request = Some(q);
            }
        });
        let role = format!("plan-{}-annotation", s(&self.treatment, "id"));
        self.display(ui, &role, false, None);
        self.candidate_selection(ui, request);
    }
    fn candidate_selection(&mut self, ui: &mut egui::Ui, request: &mut Option<Value>) {
        egui::CollapsingHeader::new("选择同基线候选（2–4 张）")
            .default_open(true)
            .show(ui, |ui| {
                for v in self
                    .state
                    .get("eligible_versions")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    let id = s(v, "id");
                    let eligible = v.get("eligible").and_then(Value::as_bool) == Some(true);
                    let mut selected = self.selected_versions.iter().any(|s| s == id);
                    let response = ui.add_enabled(
                        eligible,
                        egui::Checkbox::new(
                            &mut selected,
                            format!(
                                "{} · {}",
                                id,
                                if eligible {
                                    s(v, "note")
                                } else {
                                    eligibility_label(s(v, "reason"))
                                }
                            ),
                        ),
                    );
                    self.controls[format!("candidate_{id}_rect")] = rect_value(response.rect);
                    if response.changed() {
                        if selected && self.selected_versions.len() < 4 {
                            self.selected_versions.push(id.into());
                        } else {
                            self.selected_versions.retain(|s| s != id);
                        }
                    }
                }
                let b = ui.add_enabled(
                    (2..=4).contains(&self.selected_versions.len())
                        && self.treatment.get("confirmed").and_then(Value::as_bool) == Some(true),
                    egui::Button::new("按目标对比候选"),
                );
                self.controls["compare_prepare_button_rect"] = rect_value(b.rect);
                if b.clicked() {
                    let mut q = self.request("treatment_compare");
                    q["treatment_id"] = json!(s(&self.treatment, "id"));
                    q["version_ids"] = json!(self.selected_versions);
                    *request = Some(q);
                }
            });
    }
    fn review_ui(&mut self, ui: &mut egui::Ui, request: &mut Option<Value>, status: &Value) {
        let old = self.candidate.clone();
        ui.horizontal_wrapped(|ui| {
            let picker = egui::ComboBox::from_id_salt("treatment-review-candidate")
                .selected_text(format!("候选 {}", self.candidate))
                .show_ui(ui, |ui| {
                    for c in self
                        .comparison
                        .get("candidates")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                    {
                        let id = s(c, "version_id");
                        let option = ui.selectable_value(
                            &mut self.candidate,
                            id.into(),
                            format!("{} · {}", id, s(c, "label")),
                        );
                        self.controls[format!("candidate_option_{id}_rect")] =
                            rect_value(option.rect);
                    }
                });
            self.controls["candidate_picker_rect"] = rect_value(picker.response.rect);
            self.objective_picker(ui);
        });
        if old != self.candidate {
            let mut q = self.request("treatment_state");
            q["treatment_id"] = json!(s(&self.treatment, "id"));
            q["comparison_id"] = json!(s(&self.comparison, "id"));
            q["version_id"] = json!(self.candidate);
            *request = Some(q);
            self.evidence_index = 0;
            self.show_before = false;
            self.restore_observation();
        }
        let objective_id = self
            .objectives
            .get(self.index)
            .map(|o| o.id.as_str())
            .unwrap_or("");
        let comparison_issues = self.comparison.get("issues");
        self.issue_options = comparison_issues
            .or_else(|| status.get("quality_issues"))
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter(|i| {
                s(i, "version_id") == self.candidate
                    && if comparison_issues.is_some() {
                        s(i, "objective_id") == objective_id
                    } else {
                        s(i, "treatment_id") == s(&self.treatment, "id")
                            && s(i, "treatment_objective") == objective_id
                    }
                    && s(i, "state") == "open"
            })
            .cloned()
            .collect();
        if !self.selected_issue.is_empty()
            && !self
                .issue_options
                .iter()
                .any(|i| s(i, "id") == self.selected_issue)
            && (comparison_issues.is_some() || !status.is_null())
        {
            self.selected_issue.clear();
        }
        let evidence = self.evidence();
        let old_evidence = self.evidence_index;
        ui.horizontal_wrapped(|ui| {
            let picker = egui::ComboBox::from_id_salt("treatment-evidence")
                .selected_text(
                    evidence
                        .get(self.evidence_index)
                        .map(evidence_label)
                        .unwrap_or_else(|| "选择对照证据".into()),
                )
                .show_ui(ui, |ui| {
                    for (i, e) in evidence.iter().enumerate() {
                        let option =
                            ui.selectable_value(&mut self.evidence_index, i, evidence_label(e));
                        self.controls[format!("evidence_option_{i}_rect")] =
                            rect_value(option.rect);
                    }
                });
            self.controls["evidence_picker_rect"] = rect_value(picker.response.rect);
            if old_evidence != self.evidence_index {
                self.show_before = false;
            }
            if let Some(e) = evidence.get(self.evidence_index) {
                let b = ui.button("对照看图");
                self.controls["compare_toggle_button_rect"] = rect_value(b.rect);
                if b.clicked() {
                    self.show_before = !self.show_before;
                }
                ui.label(if self.show_before {
                    if s(e, "comparison") == "repair" {
                        "当前显示：修复前"
                    } else {
                        "当前显示：稳定基线"
                    }
                } else {
                    "当前显示：候选"
                });
            }
        });
        if let Some(e) = evidence.get(self.evidence_index) {
            let id = s(e, "id");
            let role = format!(
                "review-{}-{id}-{}",
                s(&self.comparison, "id"),
                if self.show_before { "before" } else { "after" }
            );
            self.display(
                ui,
                &role,
                matches!(s(e, "view"), "native" | "issue_native"),
                Some(id),
            );
            let viewed =
                self.seen.contains(&(id.into(), false)) && self.seen.contains(&(id.into(), true));
            let b = ui.add_enabled(
                viewed,
                egui::Button::new(if self.ack.contains(id) {
                    "已检查这组对照"
                } else {
                    "确认已检查此组对照"
                }),
            );
            self.controls["acknowledge_button_rect"] = rect_value(b.rect);
            if b.clicked() {
                self.ack.insert(id.into());
            }
        }
        egui::CollapsingHeader::new("记录目标收益与细节验收")
            .default_open(true)
            .show(ui, |ui| {
                if let Some(o) = self.objectives.get(self.index) {
                    ui.small(format!("目标：{} · 验收：{}", o.target, o.acceptance));
                }
                ui.horizontal_wrapped(|ui| {
                    ui.label("目标收益");
                    for (k, l) in [
                        ("uninspected", "未评"),
                        ("improved", "明显改善"),
                        ("unchanged", "改善不足"),
                        ("worse", "变差"),
                    ] {
                        let b = ui.selectable_value(&mut self.benefit, k.into(), l);
                        self.controls[format!("benefit_{k}_rect")] = rect_value(b.rect);
                    }
                });
                let b = ui.add(
                    egui::TextEdit::singleline(&mut self.benefit_note)
                        .desired_width(700.0)
                        .hint_text("具体描述整体收益或仍需改善的部位"),
                );
                self.controls["benefit_note_rect"] = rect_value(b.rect);
                ui.horizontal_wrapped(|ui| {
                    ui.label("结构细节");
                    for (k, l) in [
                        ("uninspected", "未检查"),
                        ("passed", "通过"),
                        ("failed", "需返修"),
                    ] {
                        let b = ui.selectable_value(&mut self.details, k.into(), l);
                        self.controls[format!("details_{k}_rect")] = rect_value(b.rect);
                    }
                });
                let b = ui.add(
                    egui::TextEdit::singleline(&mut self.details_note)
                        .desired_width(700.0)
                        .hint_text("具体描述关联结构、保护区域、材质与融合情况"),
                );
                self.controls["details_note_rect"] = rect_value(b.rect);
                let failed = matches!(self.benefit.as_str(), "unchanged" | "worse")
                    || self.details == "failed";
                if !failed {
                    self.issue_location = false;
                }
                let b = ui.add_enabled(
                    failed,
                    egui::Checkbox::new(
                        &mut self.issue_location,
                        "问题位于关联部位，指定实际返修位置",
                    ),
                );
                self.controls["issue_location_checkbox_rect"] = rect_value(b.rect);
                if b.changed() && self.issue_location {
                    self.issue_rect = self
                        .objectives
                        .get(self.index)
                        .map(|o| o.rect)
                        .unwrap_or([0, 0, 1, 1]);
                }
                if self.issue_location {
                    ui.horizontal_wrapped(|ui| {
                        ui.label("当前候选原生像素");
                        for (index, label, key) in [
                            (0_usize, "x", "issue_x_rect"),
                            (1, "y", "issue_y_rect"),
                            (2, "宽", "issue_width_rect"),
                            (3, "高", "issue_height_rect"),
                        ] {
                            ui.label(label);
                            let maximum = if index.is_multiple_of(2) {
                                self.dimensions[0]
                            } else {
                                self.dimensions[1]
                            };
                            let minimum = if index < 2 { 0 } else { 1 };
                            let b = ui.add(
                                egui::DragValue::new(&mut self.issue_rect[index])
                                    .range(minimum..=maximum as i32)
                                    .speed(1.0),
                            );
                            self.controls[key] = rect_value(b.rect);
                        }
                    });
                    ui.small("将位置落在所选目标的关联区域内；返修会同时检查该位置和原目标。");
                }
                let b = ui.button("保存此目标评审");
                self.controls["record_button_rect"] = rect_value(b.rect);
                if b.clicked() {
                    match self.record_request() {
                        Ok(q) => *request = Some(q),
                        Err(e) => self.aborted(&e),
                    }
                }
                if let Some(o) = self.objectives.get(self.index).cloned() {
                    if !self.issue_options.is_empty() {
                        let picker = egui::ComboBox::from_id_salt("treatment-repair-issue")
                            .selected_text(if self.selected_issue.is_empty() {
                                "选择已记录的返修问题"
                            } else {
                                &self.selected_issue
                            })
                            .show_ui(ui, |ui| {
                                for issue in &self.issue_options {
                                    let id = s(issue, "id");
                                    let option = ui.selectable_value(
                                        &mut self.selected_issue,
                                        id.into(),
                                        format!("{} · {}", id, s(issue, "label")),
                                    );
                                    self.controls[format!("issue_option_{id}_rect")] =
                                        rect_value(option.rect);
                                }
                            });
                        self.controls["issue_picker_rect"] = rect_value(picker.response.rect);
                    }
                    let issue_selected =
                        !self.selected_issue.is_empty() || self.issue_options.len() == 1;
                    ui.horizontal_wrapped(|ui| {
                        if self.current != self.candidate {
                            let b = ui.button("采用所选候选为当前版本");
                            self.controls["adopt_button_rect"] = rect_value(b.rect);
                            if b.clicked() {
                                let mut q = self.request("adopt");
                                q["version_id"] = json!(self.candidate);
                                *request = Some(q);
                            }
                        } else {
                            let b = ui.add_enabled(
                                issue_selected,
                                egui::Button::new("准备此目标局部返修"),
                            );
                            self.controls["repair_button_rect"] = rect_value(b.rect);
                            if b.clicked() {
                                let mut q = self.request("treatment_repair");
                                q["comparison_id"] = json!(s(&self.comparison, "id"));
                                q["version_id"] = json!(self.candidate);
                                q["objective_id"] = json!(o.id);
                                if !self.selected_issue.is_empty() {
                                    q["issue_id"] = json!(self.selected_issue);
                                }
                                *request = Some(q);
                            }
                        }
                        let b = ui.add_enabled(
                            issue_selected && self.current != self.candidate,
                            egui::Button::new("复查当前修复结果"),
                        );
                        self.controls["recheck_button_rect"] = rect_value(b.rect);
                        if b.clicked() {
                            let mut q = self.request("treatment_recheck");
                            q["comparison_id"] = json!(s(&self.comparison, "id"));
                            q["version_id"] = json!(self.current);
                            q["objective_id"] = json!(o.id);
                            if !self.selected_issue.is_empty() {
                                q["issue_id"] = json!(self.selected_issue);
                            }
                            *request = Some(q);
                        }
                    });
                }
            });
        if !self.repair.is_null() {
            if ui.button("进入局部回贴").clicked() {
                self.navigate = Some("patch".into());
            }
            if let Some((_, texture)) = self.assets.get("repair-plan") {
                let size = texture.size_vec2();
                let scale = (ui.available_width() / size.x).min(280.0 / size.y).min(1.0);
                ui.image((texture.id(), size * scale));
            }
        }
    }
    fn display(&mut self, ui: &mut egui::Ui, role: &str, native: bool, evidence_id: Option<&str>) {
        let Some((_, texture)) = self.assets.get(role).cloned() else {
            ui.label("正在载入对应图片，请读取当前方案或候选。");
            return;
        };
        let height = 720.0 / ui.ctx().pixels_per_point();
        if native {
            let output = egui::ScrollArea::both()
                .id_salt(("treatment-native", role))
                .max_height(height)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let response = ui.image((
                        texture.id(),
                        texture.size_vec2() / ui.ctx().pixels_per_point(),
                    ));
                    self.controls["comparison_rect"] = rect_value(response.rect);
                    self.controls["comparison_clip_rect"] = rect_value(ui.clip_rect());
                    self.controls["comparison_image_rect"] = rect_value(response.rect);
                    self.controls["comparison_fade_strength"] =
                        json!(ui.spacing().scroll.fade.strength);
                    if ui.is_rect_visible(response.rect)
                        && let Some(id) = evidence_id
                    {
                        self.seen.insert((id.into(), self.show_before));
                    }
                });
            self.controls["native_viewport_rect"] = rect_value(output.inner_rect);
        } else {
            let (rect, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
            let size = texture.size_vec2();
            let scale = (rect.width() / size.x).min(rect.height() / size.y);
            let image = Rect::from_center_size(rect.center(), size * scale);
            ui.painter().rect_filled(rect, 3.0, Color32::from_gray(18));
            ui.painter().image(
                texture.id(),
                image,
                Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
                Color32::WHITE,
            );
            self.controls["comparison_rect"] = rect_value(rect);
            self.controls["comparison_clip_rect"] = rect_value(ui.clip_rect());
            self.controls["comparison_image_rect"] = rect_value(image);
            self.controls["comparison_fade_strength"] = json!(ui.spacing().scroll.fade.strength);
            if ui.is_rect_visible(rect)
                && let Some(id) = evidence_id
            {
                self.seen.insert((id.into(), self.show_before));
            }
        }
    }
}
fn rect_value(r: Rect) -> Value {
    json!([r.min.x, r.min.y, r.max.x, r.max.y])
}
fn kind_label(kind: &str) -> &str {
    KINDS
        .iter()
        .find(|(k, _)| *k == kind)
        .map(|(_, l)| *l)
        .unwrap_or(kind)
}
fn evidence_label(e: &Value) -> String {
    format!(
        "{} · {} · {}",
        if s(e, "comparison") == "repair" {
            "修复前后"
        } else {
            "稳定基线"
        },
        match s(e, "view") {
            "whole" => "整体",
            "native" => "原尺寸细节",
            "issue_native" => "实际问题原尺寸",
            "issue_context" => "实际问题邻域",
            "context" => "关联上下文",
            v => v,
        },
        s(e, "objective_id")
    )
}
fn eligibility_label(reason: &str) -> &str {
    match reason {
        "baseline_reference" => "基线参照",
        "plan_unconfirmed" => "方案未确认",
        "unrelated_baseline" => "基线不一致",
        "frame_changed" => "画幅不一致",
        "wrong_plan" => "方案不同",
        "technical_review_required" => "待技术检查",
        other => other,
    }
}
fn draw_region(painter: &egui::Painter, t: Transform, r: &[i32; 4], label: &str, color: Color32) {
    let rect = Rect::from_min_max(t.screen([r[0], r[1]]), t.screen([r[0] + r[2], r[1] + r[3]]));
    painter.rect_stroke(rect, 0.0, Stroke::new(1.5, color), egui::StrokeKind::Inside);
    painter.text(
        rect.min,
        egui::Align2::LEFT_TOP,
        label,
        egui::FontId::proportional(12.0),
        color,
    );
}
pub fn handles_response(op: &str) -> bool {
    matches!(
        op,
        "treatment_prepare"
            | "treatment_confirm"
            | "treatment_state"
            | "treatment_compare"
            | "treatment_record"
            | "treatment_repair"
            | "treatment_recheck"
    )
}
pub fn asset_paths(request: &Value, response: &Value) -> Vec<(String, String)> {
    let op = s(request, "op");
    if !handles_response(op) {
        return vec![];
    }
    let r = response.get("result").unwrap_or(&Value::Null);
    let mut out = vec![];
    let treatment = r.get("treatment").or_else(|| r.get("selected_treatment"));
    if let Some(t) = treatment {
        for (role, key) in [
            ("annotation", "annotation_path"),
            ("source", "source_preview_path"),
        ] {
            if let Some(path) = t.get(key).and_then(Value::as_str) {
                out.push((format!("plan-{}-{role}", s(t, "id")), path.into()));
            }
        }
    }
    if let Some(c) = r.get("comparison").or_else(|| r.get("selected_comparison")) {
        let selected = r
            .get("selected_version_id")
            .and_then(Value::as_str)
            .or_else(|| request.get("version_id").and_then(Value::as_str))
            .or_else(|| {
                request
                    .pointer("/observations/0/version_id")
                    .and_then(Value::as_str)
            })
            .or_else(|| c.pointer("/version_ids/0").and_then(Value::as_str))
            .unwrap_or("");
        for e in c
            .get("evidence")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter(|e| s(e, "version_id") == selected)
        {
            for (side, key) in [("before", "before_path"), ("after", "after_path")] {
                if let Some(path) = e.get(key).and_then(Value::as_str) {
                    out.push((
                        format!("review-{}-{}-{side}", s(c, "id"), s(e, "id")),
                        path.into(),
                    ));
                }
            }
        }
    }
    if op == "treatment_repair"
        && let Some(path) = r.get("plan_preview_path").and_then(Value::as_str)
    {
        out.push(("repair-plan".into(), path.into()));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fresh_fixture(ctx:&egui::Context) -> (TreatmentPanel,Value) {
        let project=std::env::current_dir().unwrap().to_string_lossy().into_owned();let sha="a".repeat(64);
        let texture=ctx.load_texture("synthetic-whole-frame",egui::ColorImage::from_rgba_unmultiplied([1,1],&[80,90,100,255]),egui::TextureOptions::LINEAR);
        let mut p=TreatmentPanel::default();p.sync(&project,"v1",[128,96],Some(&texture));
        let status=json!({"schema_version":1,"plan_authority_complete":true,"project_path":project,"project_id":"p","current_version":"v1","versions":[{"id":"v1","parent_id":null,"image":{"width":128,"height":96,"sha256":sha}}],"plans":[],"treatments":[],"treatment_confirmations":[]});
        (p,status)
    }
    #[test]
    fn whole_frame_button_seeds_exact_unconfirmed_draft_and_refuses_existing_work() {
        let ctx=egui::Context::default();let (mut p,status)=fresh_fixture(&ctx);
        let draw=|p:&mut TreatmentPanel,events:Vec<egui::Event>| {let mut request=None;let mut out=ctx.run_ui(egui::RawInput{screen_rect:Some(Rect::from_min_size(Pos2::ZERO,vec2(1200.0,1000.0))),events,..Default::default()},|ui|{request=p.ui(ui,&status,900.0,0.0,None,true);});out.textures_delta.clear();request};
        assert!(draw(&mut p,vec![]).is_none());let rect=p.controls["whole_frame_seed_rect"].as_array().unwrap();let pos=pos2(((rect[0].as_f64().unwrap()+rect[2].as_f64().unwrap())/2.0) as f32,((rect[1].as_f64().unwrap()+rect[3].as_f64().unwrap())/2.0) as f32);
        let mouse=|pressed|egui::Event::PointerButton{pos,button:egui::PointerButton::Primary,pressed,modifiers:egui::Modifiers::NONE};
        draw(&mut p,vec![egui::Event::PointerMoved(pos),mouse(true)]);assert!(draw(&mut p,vec![mouse(false)]).is_none());
        assert_eq!(p.objectives.len(),1);assert_eq!(p.objectives[0].rect,[0,0,128,96]);assert!(p.objectives[0].protect.is_empty());assert!(p.treatment.is_null());
        let q=p.prepare_request(None).unwrap();assert_eq!(q["op"],"treatment_prepare");assert_eq!(q["require_no_existing_plan"],true);assert_eq!(q["expected_source_sha256"],"a".repeat(64));assert!(q.get("confirm").is_none());
        assert!(p.whole_frame_seed(&status,true).is_err());
        let (p,mut status)=fresh_fixture(&ctx);status["plans"]=json!([{"id":"existing"}]);assert!(p.whole_frame_seed(&status,true).is_err());
        let (mut p,status)=fresh_fixture(&ctx);p.label="未保存的草稿".into();assert!(p.whole_frame_seed(&status,true).is_err());assert_eq!(p.label,"未保存的草稿");
        let (p,status)=fresh_fixture(&ctx);assert!(p.whole_frame_seed(&status,false).is_err());
        let (p,mut status)=fresh_fixture(&ctx);status["versions"][0]["image"]["width"]=json!(6000);status["versions"][0]["image"]["height"]=json!(4001);assert!(p.whole_frame_seed(&status,true).unwrap_err().contains("2400"));
    }
    fn goal() -> Objective {
        Objective {
            id: "goal-1".into(),
            label: "整体脸型".into(),
            kind: "face".into(),
            target: "整体下颌更利落且保留表情联动".into(),
            rect: [100, 200, 300, 400],
            linked: vec![Region {
                id: "linked-2".into(),
                kind: "body".into(),
                label: "头发到肩颈的完整联系".into(),
                rect: [50, 100, 450, 650],
            }],
            protect: vec![],
            acceptance: "眼妆唇妆清晰，肩颈关系自然协调".into(),
        }
    }
    fn setup() -> TreatmentPanel {
        let mut p = TreatmentPanel::default();
        p.sync("p", "v1", [1000, 1600], None);
        p.objectives.push(goal());
        p
    }
    fn comparison() -> Value {
        let mut evidence = vec![];
        for candidate in ["v2", "v3"] {
            for (view, id) in [
                ("whole", "whole"),
                ("native", "native"),
                ("context", "context"),
            ] {
                evidence.push(json!({"id":format!("{candidate}-{id}"),"version_id":candidate,"objective_id":if view=="whole"{Value::Null}else{json!("goal-1")},"view":view,"comparison":"baseline","before_path":format!("{candidate}-{id}-before.png"),"after_path":format!("{candidate}-{id}-after.png")}));
            }
        }
        json!({"id":"c1","version_ids":["v2","v3"],"candidates":[{"version_id":"v2","label":"A"},{"version_id":"v3","label":"B"}],"evidence":evidence,"observations":[]})
    }
    #[test]
    fn plan_request_requires_meaningful_target_and_linked_context() {
        let mut p = setup();
        assert_eq!(p.prepare_request(None).unwrap()["op"], "treatment_prepare");
        assert!(p.prepare_request(None).unwrap().get("confirm").is_none());
        p.objectives[0].linked.clear();
        assert!(p.prepare_request(None).is_err());
        p.objectives[0] = goal();
        p.objectives[0].target = "更美".into();
        assert!(p.prepare_request(None).is_err());
    }
    #[test]
    fn filtered_candidate_assets_never_decode_other_candidate_or_export() {
        let c = comparison();
        let r = json!({"result":{"selected_comparison":c,"selected_version_id":"v3"}});
        let paths = asset_paths(&json!({"op":"treatment_state","version_id":"v3"}), &r);
        assert_eq!(paths.len(), 6);
        assert!(paths.iter().all(|(_, path)| path.starts_with("v3")));
        assert!(asset_paths(&json!({"op":"export_psd"}), &r).is_empty());
    }
    #[test]
    fn record_requires_candidate_specific_complete_viewing() {
        let mut p = setup();
        p.load_comparison(&comparison(), Some("v2"));
        p.benefit = "improved".into();
        p.details = "passed".into();
        p.benefit_note = "完整脸型与头颈的协调已有改善".into();
        p.details_note = "眼唇妆容保留，完整肩颈连接连续".into();
        for view in ["whole", "native", "context"] {
            p.ack.insert(format!("v3-{view}"));
        }
        assert!(p.record_request().is_err());
        for view in ["whole", "native", "context"] {
            p.ack.insert(format!("v2-{view}"));
        }
        let q = p.record_request().unwrap();
        assert_eq!(q["observations"][0]["version_id"], "v2");
        assert_eq!(q["observations"][0]["benefit"], "improved");
        assert!(q.get("adopt").is_none());
    }
    #[test]
    fn repair_review_needs_both_baseline_and_failed_input_evidence() {
        let mut p = setup();
        let mut c = comparison();
        c["repair"] = json!({"objective_id":"goal-1"});
        p.load_comparison(&c, Some("v2"));
        p.benefit = "improved".into();
        p.details = "passed".into();
        p.benefit_note = "当前修复改善了上一版僵硬的轮廓".into();
        p.details_note = "原妆容与肩颈仍保留，局部衔接连续".into();
        for view in ["whole", "native", "context"] {
            p.ack.insert(format!("v2-{view}"));
        }
        assert!(p.record_request().is_err());
        for view in ["whole", "native", "context"] {
            let id = format!("repair-{view}");
            p.comparison["evidence"].as_array_mut().unwrap().push(json!({"id":id,"version_id":"v2","objective_id":if view=="whole"{Value::Null}else{json!("goal-1")},"view":view,"comparison":"repair"}));
            p.ack.insert(id);
        }
        assert!(p.record_request().is_err());
        for comparison in ["baseline", "repair"] {
            for view in ["issue_native", "issue_context"] {
                let id = format!("{comparison}-{view}");
                p.comparison["evidence"].as_array_mut().unwrap().push(json!({"id":id,"version_id":"v2","objective_id":"goal-1","view":view,"comparison":comparison}));
                p.ack.insert(id);
            }
        }
        assert!(p.record_request().is_ok());
    }
    #[test]
    fn failure_location_is_candidate_bound_and_never_attached_to_passing_goal() {
        let mut p = setup();
        p.load_comparison(&comparison(), Some("v2"));
        p.benefit = "worse".into();
        p.details = "failed".into();
        p.benefit_note = "脸旁关联衣料出现了新黑色弧形结构".into();
        p.details_note = "问题实际位于脸下方衣料而非五官".into();
        for view in ["whole", "native", "context"] {
            p.ack.insert(format!("v2-{view}"));
        }
        p.issue_location = true;
        p.issue_rect = [110, 630, 80, 90];
        let q = p.record_request().unwrap();
        assert_eq!(
            q["observations"][0]["issue_rect"],
            json!([110, 630, 80, 90])
        );
        p.benefit = "improved".into();
        p.details = "passed".into();
        assert!(p.record_request().is_err());
        p.candidate = "v3".into();
        p.selected_issue = "old-issue".into();
        p.restore_observation();
        assert!(!p.issue_location);
        assert!(p.selected_issue.is_empty());
    }
    #[test]
    fn reloading_plan_uses_original_native_dimensions_and_unique_region_ids() {
        let mut p = setup();
        p.load_treatment(&json!({"id":"t1","source_version":"v1","native_size":[4000,6000],"style":"natural","objectives":[goal()],"guides":[]}));
        assert_eq!(p.dimensions, [4000, 6000]);
        assert!(p.next_id > 2);
        p.sync("p", "v2", [4000, 6000], None);
        assert_eq!(s(&p.treatment, "id"), "t1");
        p.sync("other", "x1", [100, 200], None);
        assert!(p.treatment.is_null());
        assert!(p.comparison.is_null());
        assert!(p.assets.is_empty());
    }
    #[test]
    fn loading_another_comparison_clears_prior_acknowledgements() {
        let mut p = setup();
        p.load_comparison(&comparison(), Some("v2"));
        p.ack.insert("v2-whole".into());
        p.seen.insert(("v2-whole".into(), true));
        let mut c = comparison();
        c["id"] = json!("c2");
        p.load_comparison(&c, None);
        assert!(p.ack.is_empty());
        assert!(p.seen.is_empty());
        assert!(!p.show_before);
    }
    #[test]
    fn actual_mouse_drag_and_click_create_native_goals_linkage_protection_and_guides() {
        let ctx = egui::Context::default();
        let texture = ctx.load_texture(
            "treatment-pick",
            egui::ColorImage::from_rgba_unmultiplied([100, 160], &vec![255; 100 * 160 * 4]),
            egui::TextureOptions::LINEAR,
        );
        let mut p = TreatmentPanel::default();
        p.sync("p", "v1", [1000, 1600], Some(&texture));
        let frame = |p: &mut TreatmentPanel, events| {
            let mut o = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900.0, 700.0))),
                    events,
                    ..Default::default()
                },
                |ui| p.canvas(ui, 600.0, 0.0),
            );
            o.textures_delta.clear();
        };
        frame(&mut p, vec![]);
        let r = p.controls["image_rect"].as_array().unwrap();
        let min = pos2(r[0].as_f64().unwrap() as f32, r[1].as_f64().unwrap() as f32);
        let size = vec2(
            r[2].as_f64().unwrap() as f32 - min.x,
            r[3].as_f64().unwrap() as f32 - min.y,
        );
        let at = |x: f32, y: f32| min + vec2(x / 1000.0 * size.x, y / 1600.0 * size.y);
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        for (tool, a, b) in [
            (Tool::Objective, [150.0, 350.0], [450.0, 850.0]),
            (Tool::Linked, [100.0, 250.0], [550.0, 1000.0]),
            (Tool::Protect, [200.0, 450.0], [250.0, 500.0]),
            (Tool::Line, [300.0, 350.0], [300.0, 850.0]),
        ] {
            p.tool = tool;
            let a = at(a[0], a[1]);
            let b = at(b[0], b[1]);
            frame(&mut p, vec![egui::Event::PointerMoved(a), button(a, true)]);
            frame(&mut p, vec![egui::Event::PointerMoved(b)]);
            frame(&mut p, vec![button(b, false)]);
        }
        p.tool = Tool::Anchor;
        let pos = at(300.0, 500.0);
        frame(
            &mut p,
            vec![egui::Event::PointerMoved(pos), button(pos, true)],
        );
        frame(&mut p, vec![button(pos, false)]);
        assert_eq!(p.objectives.len(), 1);
        assert_eq!(p.objectives[0].linked.len(), 1);
        assert_eq!(p.objectives[0].protect.len(), 1);
        assert_eq!(p.guides.len(), 2);
        assert!(
            p.objectives[0]
                .rect
                .iter()
                .zip([150, 350, 300, 500])
                .all(|(a, b)| (*a - b).abs() <= 2)
        );
        assert_eq!(p.guides[1].kind, "anchor");
    }
    #[test]
    fn annotation_does_not_confirm_without_actual_button_click() {
        let ctx = egui::Context::default();
        let mut p = setup();
        p.load_treatment(&json!({"id":"t1","source_version":"v1","native_size":[1000,1600],"style":"natural","objectives":[goal()],"guides":[],"confirmed":false}));
        p.view = "plan".into();
        let mut output = None;
        {
            let mut frame = |p: &mut TreatmentPanel, events| {
                let mut o = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 1000.0))),
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        output = p.ui(ui, &Value::Null, 900.0, 0.0, None, false);
                    },
                );
                o.textures_delta.clear();
            };
            frame(&mut p, vec![]);
            let r = p.controls["confirm_button_rect"].as_array().unwrap();
            let pos = pos2(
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
        }
        assert_eq!(output.unwrap()["op"], "treatment_confirm");
        assert_eq!(p.treatment["confirmed"], false);
    }
}

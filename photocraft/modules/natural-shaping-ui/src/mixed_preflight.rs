//! Read-only, explicitly requested sampling of a manually selected native area.
use egui::Color32;
use serde_json::{Value, json};

pub const OP: &str = "mixed_material_preflight_ui";

#[derive(Default)]
pub struct Panel {
    rect: [i32; 4],
    step: f64,
    budget: u32,
    use_limit: bool,
    limit: f64,
    epoch: u64,
    inputs: Value,
    pending: Option<(u64, Value)>,
    result: Value,
    message: String,
    controls: Value,
    initialized: bool,
}
impl Panel {
    pub fn clear_controls(&mut self) {
        self.controls = json!({});
    }
    pub fn reset_authority(&mut self) {
        self.inputs = Value::Null;
        self.pending = None;
        self.bump();
    }
    fn init(&mut self) {
        if !self.initialized {
            self.rect = [0, 0, 64, 64];
            self.step = 1.0;
            self.budget = 10000;
            self.limit = 4.0;
            self.initialized = true;
        }
    }
    fn form(&self) -> Value {
        json!({"rect":self.rect,"step":self.step,"budget":self.budget,"use_limit":self.use_limit,"limit":self.limit})
    }
    fn bump(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        self.result = Value::Null;
        self.message.clear();
    }
    fn source(status: &Value, current: &str) -> Value {
        status["versions"]
            .as_array()
            .and_then(|v| v.iter().find(|x| super::s(x, "id") == current))
            .map(|v| v["image"].clone())
            .unwrap_or(Value::Null)
    }
    fn scope(status: &Value) -> Value {
        json!({"current_version":status["current_version"],"plans":status["plans"],"treatments":status["treatments"],"treatment_confirmations":status["treatment_confirmations"],"plan_authority_complete":status["plan_authority_complete"]})
    }
    pub fn bind(
        &mut self,
        (project, base, stable, dimensions, groups, mask): (
            &str,
            &str,
            &str,
            [u32; 2],
            Value,
            &str,
        ),
        status: &Value,
    ) {
        self.init();
        let records = status["quality_masks"].as_array();
        let matching: Vec<&Value> = records
            .into_iter()
            .flatten()
            .filter(|m| super::s(m, "id") == mask)
            .collect();
        let selected = if matching.len() == 1 {
            matching[0].clone()
        } else {
            Value::Null
        };
        let jobs: Vec<&Value> = status["jobs"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|j| super::s(j, "id") == super::s(&selected, "job_id"))
            .collect();
        let job = if !super::s(&selected, "job_id").is_empty() && jobs.len() == 1 {
            jobs[0].clone()
        } else {
            Value::Null
        };
        let now = json!({"project":project,"base":base,"stable":stable,"dimensions":dimensions,"groups":groups,"mask":mask,"record":selected,"job":job,"source":Self::source(status,base),"scope":Self::scope(status)});
        if self.inputs != now {
            self.inputs = now;
            self.bump();
        }
    }
    fn valid(&self) -> bool {
        let p = &self.inputs;
        let [x, y, w, h] = self.rect;
        let dims = p["dimensions"].as_array();
        let d = dims.and_then(|d| Some((d.first()?.as_u64()?, d.get(1)?.as_u64()?)));
        let rect_valid = d.is_some_and(|(dw, dh)| {
            x >= 0
                && y >= 0
                && (1..=1024).contains(&w)
                && (1..=1024).contains(&h)
                && (x as u64 + w as u64) <= dw
                && (y as u64 + h as u64) <= dh
                && dw.checked_mul(dh).is_some_and(|n| n <= 16_000_000)
        });
        let m = &p["record"];
        !super::s(p, "project").is_empty()
            && !super::s(p, "base").is_empty()
            && p["base"] == p["stable"]
            && p["scope"]["current_version"] == p["base"]
            && p["scope"]["plan_authority_complete"] == true
            && is_sha256(&p["source"]["sha256"])
            && !super::s(p, "mask").is_empty()
            && m["base_version"] == p["base"]
            && m["base_sha256"] == p["source"]["sha256"]
            && !super::s(m, "job_id").is_empty()
            && p["job"]["id"] == m["job_id"]
            && p["job"]["base_version"] == p["base"]
            && p["job"]["base_sha256"] == p["source"]["sha256"]
            && is_sha256(&m["mask"]["sha256"])
            && is_sha256(&m["protection"]["sha256"])
            && p["groups"].as_array().is_some_and(|g| !g.is_empty())
            && rect_valid
            && self.step.is_finite()
            && (0.25..=16.0).contains(&self.step)
            && (1..=100000).contains(&self.budget)
            && (!self.use_limit || self.limit.is_finite() && (0.0..=256.0).contains(&self.limit))
    }
    fn request(&self) -> Option<Value> {
        if !self.valid() {
            return None;
        }
        let p = &self.inputs;
        let m = &p["record"];
        Some(
            json!({"op":OP,"project":p["project"],"expected_version":p["base"],"base_version":p["stable"],"source_sha256":p["source"]["sha256"],"groups":p["groups"],"mask_id":p["mask"],"mask_sha256":m["mask"]["sha256"],"protection_sha256":m["protection"]["sha256"],"rect":self.rect,"sample_step":self.step,"sample_budget":self.budget,"displacement_limit":if self.use_limit {json!(self.limit)} else {Value::Null}}),
        )
    }
    pub fn submitted(&mut self, request: &Value) {
        if super::s(request, "op") == OP {
            self.pending = self
                .request()
                .filter(|q| q == request)
                .map(|q| (self.epoch, q));
            self.result = Value::Null;
        }
    }
    pub fn failed(&mut self, message: &str) {
        self.pending = None;
        self.result = Value::Null;
        self.message = friendly_error(message);
    }
    pub fn completed(&mut self, response: &Value, status: &Value) {
        let Some((epoch, request)) = self.pending.take() else {
            self.failed("预检请求已失效，请重新检测。");
            return;
        };
        if epoch != self.epoch
            || self.request().as_ref() != Some(&request)
            || Self::scope(status) != self.inputs["scope"]
            || Self::source(status, super::s(&request, "expected_version")) != self.inputs["source"]
        {
            self.failed("底图、方案或草稿已改变；旧预检结果已丢弃。");
            return;
        }
        let matches = status["quality_masks"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter(|m| super::s(m, "id") == super::s(&request, "mask_id"))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        if matches.len() != 1 || *matches[0] != self.inputs["record"] {
            self.failed("蒙版状态已改变；旧预检结果已丢弃。");
            return;
        }
        let jobs: Vec<&Value> = status["jobs"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|j| super::s(j, "id") == super::s(matches[0], "job_id"))
            .collect();
        if jobs.len() != 1 || *jobs[0] != self.inputs["job"] {
            self.failed("蒙版关联任务状态已改变；旧预检结果已丢弃。");
            return;
        }
        let r = &response["result"];
        let id = &r["identity"];
        for (rk, ik) in [
            ("expected_version", "expected_version"),
            ("base_version", "base_version"),
            ("mask_id", "mask_id"),
            ("mask_sha256", "mask_sha256"),
            ("protection_sha256", "protection_sha256"),
            ("rect", "rect"),
            ("sample_step", "sample_step"),
            ("sample_budget", "sample_budget"),
            ("displacement_limit", "displacement_limit"),
        ] {
            if !equal_numberwise(&request[rk], &id[ik]) {
                self.failed("预检返回的参数与请求不一致。");
                return;
            }
        }
        let sample = &r["sample"];
        let position = sample["maximum_sample_position"].as_array();
        let count = (((f64::from(self.rect[2] - 1) / self.step).ceil() as u64) + 1)
            * (((f64::from(self.rect[3] - 1) / self.step).ceil() as u64) + 1);
        let pos_valid = position.is_some_and(|p| {
            p.len() == 2
                && p[0].as_f64().is_some_and(|x| {
                    x.is_finite()
                        && x >= f64::from(self.rect[0])
                        && x <= f64::from(self.rect[0] + self.rect[2] - 1)
                        && on_grid(x, self.rect[0], self.rect[2], self.step)
                })
                && p[1].as_f64().is_some_and(|y| {
                    y.is_finite()
                        && y >= f64::from(self.rect[1])
                        && y <= f64::from(self.rect[1] + self.rect[3] - 1)
                        && on_grid(y, self.rect[1], self.rect[3], self.step)
                })
        });
        let maximum = sample["maximum_sampled_pixels"].as_f64();
        let expected_label = maximum.map(|n| {
            if !self.use_limit {
                "no_limit_selected"
            } else if n > self.limit {
                "sample_exceeds_limit"
            } else {
                "no_sample_exceeds_limit_not_proven"
            }
        });
        if response["ok"] != true
            || id["algorithm"] != "grid_field_samples_v1"
            || id["source_sha256"] != self.inputs["source"]["sha256"]
            || id["job_id"] != self.inputs["record"]["job_id"]
            || !is_sha256(&id["compiled_field_sha256"])
            || !is_sha256(&id["plan_sha256"])
            || !equal_numberwise(&id["groups"], &request["groups"])
            || r["advisory_only"] != true
            || r["enforced_on_preview"] != false
            || r["continuous_upper_bound_certified"] != false
            || r["material_segmentation"] != false
            || r["donor_or_inverse_sampling_checked"] != false
            || r["aesthetic_acceptance"] != false
            || r["pixels_written"] != false
            || r["project_records_written"] != false
            || !is_sha256(&r["fingerprint_sha256"])
            || maximum.is_none_or(|x| !x.is_finite() || x < 0.0)
            || sample["count"].as_u64() != Some(count)
            || count > u64::from(self.budget)
            || !pos_valid
            || sample["coordinate_space"] != "source_native_pixels"
            || sample["grid_includes_endpoints"] != true
            || sample["limit_comparison"].as_str() != expected_label
        {
            self.failed("预检返回缺少可核验的身份或限制声明。");
            return;
        }
        self.result = r.clone();
        self.message = "采样完成；请结合原图与完整连接检查。".into();
    }
    pub fn inspect(&self) -> Value {
        json!({"inputs":self.inputs,"form":self.form(),"epoch":self.epoch,"pending":self.pending.is_some(),"result":self.result,"message":self.message,"controls":self.controls})
    }
    pub fn ui(&mut self, ui: &mut egui::Ui) -> Option<Value> {
        self.init();
        self.controls = json!({});
        let old = self.form();
        ui.separator();
        ui.strong("联动范围位移采样（只读）");
        ui.small("手动指定原图坐标与已保存二值责任蒙版；不识别发丝或皮肤。结果是离散采样，不证明连续上限、不检查逆采样、不约束预览，也不代表审美通过。采样预算不限制全部内存和耗时。");
        ui.horizontal_wrapped(|ui| {
            for ((value, label), key) in self.rect.iter_mut().zip(["x ", "y ", "宽 ", "高 "]).zip([
                "rect_x",
                "rect_y",
                "rect_width",
                "rect_height",
            ]) {
                let b = ui.add(egui::DragValue::new(value).prefix(label));
                self.controls[key] = control_rect(b.rect);
            }
        });
        ui.horizontal_wrapped(|ui| {
            let b = ui.add(
                egui::DragValue::new(&mut self.step)
                    .speed(0.25)
                    .range(0.25..=16.0)
                    .prefix("采样间距 "),
            );
            self.controls["step"] = control_rect(b.rect);
            let b = ui.add(
                egui::DragValue::new(&mut self.budget)
                    .range(1..=100000)
                    .prefix("采样预算 "),
            );
            self.controls["budget"] = control_rect(b.rect);
            let b = ui.checkbox(&mut self.use_limit, "比较选定限值");
            self.controls["limit_enabled"] = control_rect(b.rect);
            if self.use_limit {
                let b = ui.add(
                    egui::DragValue::new(&mut self.limit)
                        .range(0.0..=256.0)
                        .prefix("限值 px "),
                );
                self.controls["limit"] = control_rect(b.rect);
            }
        });
        if self.form() != old {
            self.bump();
        }
        let b = ui.add_enabled(
            self.valid() && self.pending.is_none(),
            egui::Button::new("检测当前联动范围"),
        );
        self.controls["run_rect"] = json!([b.rect.min.x, b.rect.min.y, b.rect.max.x, b.rect.max.y]);
        if !self.valid() {
            ui.small("请选当前底图的已保存蒙版，确认联动组与原生区域有效；核心将检查蒙版是否为二值。固定底图需等于当前母版，源图最多 1600 万像素。");
        }
        if !self.result.is_null() {
            let sample = &self.result["sample"];
            ui.label(format!(
                "最大采样位移：{:.3} px · 位置 {} · {} 点",
                sample["maximum_sampled_pixels"].as_f64().unwrap_or(0.0),
                position_label(&sample["maximum_sample_position"]),
                sample["count"]
            ));
            ui.small(format!(
                "采样对照：{}；未证明连续范围。",
                comparison_label(super::s(sample, "limit_comparison"))
            ));
        }
        if !self.message.is_empty() {
            ui.colored_label(Color32::LIGHT_YELLOW, &self.message);
        }
        if b.clicked() { self.request() } else { None }
    }
}
pub(crate) fn is_sha256(v: &Value) -> bool {
    v.as_str()
        .is_some_and(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
}
fn control_rect(r: egui::Rect) -> Value {
    json!([r.min.x, r.min.y, r.max.x, r.max.y])
}
pub(crate) fn friendly_error(message: &str) -> String {
    if message
        .split_once(':')
        .is_some_and(|(code, _)| code == "preflight_budget_exceeded")
    {
        "采样点数或计算量超过限制。请增大采样间距或缩小采样区域；如果仅是自定采样预算不足，也可在允许范围内提高预算。".into()
    } else {
        message.into()
    }
}
fn position_label(position: &Value) -> String {
    if let Some(p) = position.as_array()
        && p.len() == 2
        && let (Some(x), Some(y)) = (p[0].as_f64(), p[1].as_f64())
        && x.is_finite()
        && y.is_finite()
    {
        return format!("({x}, {y})");
    }
    "不可用".into()
}
fn comparison_label(value: &str) -> &str {
    match value {
        "no_limit_selected" => "未选择比较限值",
        "sample_exceeds_limit" => "有采样点超过比较限值",
        "no_sample_exceeds_limit_not_proven" => "采样点未超过比较限值",
        _ => "结果不可用",
    }
}
fn on_grid(coordinate: f64, start: i32, length: i32, step: f64) -> bool {
    let end = f64::from(start + length - 1);
    if (coordinate - end).abs() < 1e-7 {
        return true;
    }
    let index = (coordinate - f64::from(start)) / step;
    (index - index.round()).abs() < 1e-7
}
fn equal_numberwise(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(_), Value::Number(_)) => a.as_f64() == b.as_f64(),
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| equal_numberwise(a, b))
        }
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len()
                && a.iter()
                    .all(|(k, v)| b.get(k).is_some_and(|x| equal_numberwise(v, x)))
        }
        _ => a == b,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn budget_error_has_actionable_chinese_and_unknown_errors_remain_exact() {
        let budget =
            "preflight_budget_exceeded: The explicit sample budget cannot cover this rectangle.";
        let shown = friendly_error(budget);
        assert!(
            shown.contains("增大采样间距")
                && shown.contains("缩小采样区域")
                && shown.contains("自定采样预算不足")
        );
        let unknown = "integrity_error: The exact underlying record is damaged.";
        assert_eq!(friendly_error(unknown), unknown);
        assert_eq!(
            friendly_error("other_preflight_budget_exceeded: do not alter"),
            "other_preflight_budget_exceeded: do not alter"
        );
        let mut p = panel();
        p.failed(budget);
        assert_eq!(p.message, shown);
        p.failed(unknown);
        assert_eq!(p.message, unknown);
    }
    #[test]
    fn sample_position_has_readable_precision_and_invalid_is_unavailable() {
        assert_eq!(position_label(&json!([63.0, 63.0])), "(63, 63)");
        assert_eq!(position_label(&json!([63.25, 0.125])), "(63.25, 0.125)");
        assert_eq!(position_label(&json!([1])), "不可用");
        assert_eq!(position_label(&json!([1, "2"])), "不可用");
        assert_eq!(position_label(&Value::Null), "不可用");
    }
    #[test]
    fn clearing_hidden_control_rectangles_preserves_draft_result_and_pending() {
        let mut p = panel();
        let q = p.request().unwrap();
        p.submitted(&q);
        p.controls = json!({"run_rect":[1,2,3,4]});
        let form = p.form();
        let epoch = p.epoch;
        p.clear_controls();
        assert_eq!(p.controls, json!({}));
        assert_eq!(p.form(), form);
        assert_eq!(p.epoch, epoch);
        assert!(p.pending.is_some());
        p.completed(&response(&q), &status());
        assert!(!p.result.is_null());
        let result = p.result.clone();
        p.controls = json!({"run_rect":[1,2,3,4]});
        p.clear_controls();
        assert_eq!(p.controls, json!({}));
        assert_eq!(p.result, result);
        assert_eq!(p.form(), form);
    }
    fn status() -> Value {
        json!({"current_version":"v1","plan_authority_complete":true,
        "versions":[{"id":"v1","image":{"sha256":"a".repeat(64),"width":256,"height":256}}],
        "plans":[{"id":"plan","state":"confirmed"}],"treatments":[],"treatment_confirmations":[],
        "jobs":[{"id":"j1","base_version":"v1","base_sha256":"a".repeat(64)}],
        "quality_masks":[{"id":"m1","job_id":"j1","base_version":"v1","base_sha256":"a".repeat(64),"mask":{"sha256":"b".repeat(64)},"protection":{"sha256":"c".repeat(64)}}]})
    }
    fn groups() -> Value {
        json!([{"id":"face","strength":1.0,"drags":[{"source":[10,20],"target":[11,20]}]}])
    }
    fn panel() -> Panel {
        let mut p = Panel::default();
        p.bind(
            ("project", "v1", "v1", [256, 256], groups(), "m1"),
            &status(),
        );
        p
    }
    fn response(req: &Value) -> Value {
        let mut id = req.clone();
        id.as_object_mut().unwrap().remove("op");
        id.as_object_mut().unwrap().remove("project");
        id["algorithm"] = json!("grid_field_samples_v1");
        id["job_id"] = json!("j1");
        id["compiled_field_sha256"] = json!("d".repeat(64));
        id["plan_sha256"] = json!("e".repeat(64));
        json!({"ok":true,"result":{"identity":id,"fingerprint_sha256":"a".repeat(64),"sample":{"count":4096,"coordinate_space":"source_native_pixels","grid_includes_endpoints":true,"maximum_sampled_pixels":1.5,"maximum_sample_position":[8,9],"limit_comparison":"no_limit_selected"},"advisory_only":true,"continuous_upper_bound_certified":false,"enforced_on_preview":false,"material_segmentation":false,"donor_or_inverse_sampling_checked":false,"aesthetic_acceptance":false,"project_records_written":false,"pixels_written":false}})
    }
    #[test]
    fn mixed_preflight_only_accepts_matching_current_saved_scope() {
        let mut p = panel();
        let q = p.request().unwrap();
        p.submitted(&q);
        p.completed(&response(&q), &status());
        assert!(!p.result.is_null());
        let mut changed = status();
        changed["quality_masks"][0]["mask"]["sha256"] = json!("other");
        p.submitted(&q);
        p.completed(&response(&q), &changed);
        assert!(p.result.is_null());
        assert_eq!(p.rect, [0, 0, 64, 64]);
        assert!(!p.message.is_empty());
    }
    #[test]
    fn mixed_preflight_epoch_rejects_a_to_b_to_a_and_keeps_form() {
        let mut p = panel();
        let q = p.request().unwrap();
        p.submitted(&q);
        p.rect[0] = 1;
        p.bump();
        p.rect[0] = 0;
        p.bump();
        assert_eq!(p.request().unwrap(), q);
        p.completed(&response(&q), &status());
        assert!(p.result.is_null());
        assert_eq!(p.rect, [0, 0, 64, 64]);
    }
    #[test]
    fn mixed_preflight_actual_binding_rejects_group_mask_and_status_a_b_a() {
        for case in 0..3 {
            let mut st = status();
            let mut m2 = st["quality_masks"][0].clone();
            m2["id"] = json!("m2");
            st["quality_masks"].as_array_mut().unwrap().push(m2);
            let mut p = Panel::default();
            p.bind(("project", "v1", "v1", [256, 256], groups(), "m1"), &st);
            let q = p.request().unwrap();
            p.submitted(&q);
            let mut g = groups();
            let mut alternate = st.clone();
            let mut mask = "m1";
            match case {
                0 => g[0]["strength"] = json!(0.25),
                1 => mask = "m2",
                _ => alternate["plans"][0]["state"] = json!("draft"),
            }
            p.bind(("project", "v1", "v1", [256, 256], g, mask), &alternate);
            p.bind(("project", "v1", "v1", [256, 256], groups(), "m1"), &st);
            assert_eq!(p.request().unwrap(), q);
            p.completed(&response(&q), &st);
            assert!(p.result.is_null(), "case {case}");
            assert_eq!(p.rect, [0, 0, 64, 64]);
        }
    }
    #[test]
    fn mixed_preflight_rejects_changed_missing_or_duplicate_job_on_completion() {
        for case in 0..3 {
            let mut p = panel();
            let q = p.request().unwrap();
            p.submitted(&q);
            let mut changed = status();
            match case {
                0 => changed["jobs"][0]["state"] = json!("altered"),
                1 => changed["jobs"] = json!([]),
                _ => {
                    let job = changed["jobs"][0].clone();
                    changed["jobs"].as_array_mut().unwrap().push(job);
                }
            }
            p.bind(
                ("project", "v1", "v1", [256, 256], groups(), "m1"),
                &changed,
            );
            p.completed(&response(&q), &changed);
            assert!(p.result.is_null(), "case {case}");
            assert_eq!(p.rect, [0, 0, 64, 64]);
        }
    }
    #[test]
    fn mixed_preflight_checks_source_authority_and_protocol_declarations() {
        let mut p = panel();
        let q = p.request().unwrap();
        p.submitted(&q);
        let mut bad = response(&q);
        bad["result"]["enforced_on_preview"] = json!(true);
        p.completed(&bad, &status());
        assert!(p.result.is_null());
        p.submitted(&q);
        let mut changed = status();
        changed["plans"][0]["state"] = json!("draft");
        p.completed(&response(&q), &changed);
        assert!(p.result.is_null());
        p.submitted(&q);
        let mut bad = response(&q);
        bad["result"]["sample"]["maximum_sample_position"] = json!([1]);
        p.completed(&bad, &status());
        assert!(p.result.is_null());
    }
    #[test]
    fn mixed_preflight_rejects_wrong_job_missing_field_hash_and_off_grid_position() {
        let mut p = panel();
        let q = p.request().unwrap();
        for (path, value) in [
            ("/result/identity/job_id", json!("other")),
            ("/result/identity/compiled_field_sha256", json!("bad")),
            ("/result/identity/plan_sha256", json!("bad")),
            ("/result/sample/maximum_sample_position", json!([8.5, 9])),
        ] {
            let mut bad = response(&q);
            *bad.pointer_mut(path).unwrap() = value;
            p.submitted(&q);
            p.completed(&bad, &status());
            assert!(p.result.is_null(), "{path}");
        }
        assert!(on_grid(62.0, 0, 63, 4.0)); // End point is included even when not a regular step.
        assert!(on_grid(60.0, 0, 63, 4.0));
        assert!(!on_grid(61.0, 0, 63, 4.0));
    }
    #[test]
    fn mixed_preflight_refuses_stale_source_or_missing_saved_mask_and_preserves_draft() {
        let mut p = panel();
        p.rect = [10, 20, 30, 40];
        p.bump();
        p.bind(
            ("project", "v1", "v0", [256, 256], groups(), "m1"),
            &status(),
        );
        assert!(p.request().is_none());
        p.bind(
            ("project", "v1", "v1", [256, 256], groups(), "missing"),
            &status(),
        );
        assert!(p.request().is_none());
        assert_eq!(p.rect, [10, 20, 30, 40]);
        p.reset_authority();
        assert_eq!(p.rect, [10, 20, 30, 40]);
        assert!(p.request().is_none());
    }
    #[test]
    #[ignore = "requires isolated frozen core and synthetic fixture environment"]
    fn mixed_preflight_real_worker_response_is_accepted_by_panel() {
        let core = std::env::var("NATURAL_SHAPING_TEST_PREFLIGHT_CORE").expect("core");
        let path = std::env::var("NATURAL_SHAPING_TEST_PREFLIGHT_REQUEST").expect("request");
        let mut q: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        q["sample_step"] = json!(q["sample_step"].as_f64().unwrap());
        let settings = super::super::Settings {
            core_executable: core,
            core_arguments: vec!["request".into()],
            ..Default::default()
        };
        let done = super::super::run_mixed_preflight_task(
            &settings,
            &q,
            &std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
        )
        .unwrap();
        let status = done.status.unwrap();
        let mut p = Panel::default();
        p.bind(
            (
                super::super::s(&q, "project"),
                super::super::s(&q, "expected_version"),
                super::super::s(&q, "base_version"),
                [256, 256],
                q["groups"].clone(),
                super::super::s(&q, "mask_id"),
            ),
            &status,
        );
        p.rect = serde_json::from_value(q["rect"].clone()).unwrap();
        p.step = q["sample_step"].as_f64().unwrap();
        p.budget = q["sample_budget"].as_u64().unwrap() as u32;
        p.bump();
        assert_eq!(p.request().unwrap(), q);
        p.submitted(&q);
        p.completed(&done.response, &status);
        assert!(!p.result.is_null(), "{}", p.message);
    }
}

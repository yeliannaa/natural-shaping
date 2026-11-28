//! Optional model profiles and persisted generation queue. This module never modifies a
//! project's master or preview; completed tasks only refresh the available candidate list.
use super::{Settings, run_core, s};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::Path;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver},
};
use std::time::{Duration, Instant};

struct Done {
    op: String,
    response: Value,
    status: Option<Value>,
    project_status: Option<Value>,
    project: String,
    model_root: String,
}

pub struct ModelPanel {
    pub config: Value,
    pub status: Value,
    pub response: Value,
    pub message: String,
    pub error: bool,
    pending: Option<Receiver<Result<Done, String>>>,
    pending_op: String,
    queued: Option<(Value, String)>,
    cancel: Option<Arc<AtomicBool>>,
    last_poll: Instant,
    loaded_root: String,
    project: String,
    prompt: String,
    selected_job: String,
    route: String,
    local_provider: String,
    cloud_provider: String,
    completion_paths: HashMap<String, String>,
    completion_failures: HashMap<String, String>,
    claim_tokens: HashMap<String, String>,
    refresh_project: Option<(String, Value)>,
    candidate_handoff: Option<String>,
    candidate_handoff_rects: HashMap<String, [f32; 4]>,
    config_dirty: bool,
}

impl Default for ModelPanel {
    fn default() -> Self {
        Self {
            config: Value::Null,
            status: json!({"tasks":[],"lanes":{"local":{"paused":false},"cloud":{"paused":false}}}),
            response: Value::Null,
            message: String::new(),
            error: false,
            pending: None,
            pending_op: String::new(),
            queued: None,
            cancel: None,
            last_poll: Instant::now(),
            loaded_root: String::new(),
            project: String::new(),
            prompt: String::new(),
            selected_job: String::new(),
            route: "local".into(),
            local_provider: "local-qwen".into(),
            cloud_provider: "codex-image".into(),
            completion_paths: HashMap::new(),
            completion_failures: HashMap::new(),
            claim_tokens: HashMap::new(),
            refresh_project: None,
            candidate_handoff: None,
            candidate_handoff_rects: HashMap::new(),
            config_dirty: false,
        }
    }
}

impl ModelPanel {
    pub fn select_prepared_job(&mut self, job: &str, prompt: &str) {
        self.selected_job = job.into();
        self.prompt = prompt.into();
    }
    pub fn busy(&self) -> bool {
        self.queued.is_some() || (self.pending.is_some() && self.pending_op != "generation_status")
    }
    pub fn has_loaded_data(&self) -> bool {
        !self.loaded_root.is_empty() || !self.response.is_null()
    }
    pub fn shutdown(&mut self) {
        self.queued = None;
        if let Some(cancel) = &self.cancel {
            cancel.store(true, Ordering::Relaxed);
        }
    }
    pub fn inspect(&self) -> Value {
        json!({"busy":self.busy(),"polling":self.pending.is_some()&&self.pending_op=="generation_status","config_dirty":self.config_dirty,"status":self.status,"response":self.response,"message":self.message,"error":self.error,"model_root":self.loaded_root,"project":self.project,"candidate_handoff_rects":self.candidate_handoff_rects})
    }
    pub fn known_task(&self, id: &str, project: &str) -> bool {
        self.status
            .get("tasks")
            .and_then(Value::as_array)
            .is_some_and(|tasks| {
                tasks
                    .iter()
                    .any(|task| s(task, "id") == id && same_project(s(task, "project"), project))
            })
    }
    pub fn take_project_refresh(&mut self) -> Option<(String, Value)> {
        self.refresh_project.take()
    }
    pub fn pending_project_refresh(&self) -> Option<(&str, &Value)> {
        self.refresh_project.as_ref().map(|(project,status)|(project.as_str(),status))
    }
    pub fn take_candidate_handoff(&mut self) -> Option<String> {
        self.candidate_handoff.take()
    }
    #[cfg(test)]
    pub(crate) fn seed_handoff_fixture(&mut self, project: &str, root: &str, tasks: Value) {
        self.project=project.into();
        self.loaded_root=root.into();
        self.status=json!({"tasks":tasks});
    }
    #[cfg(test)]
    pub(crate) fn seed_pending_status_fixture(&mut self, project:&str, root:&str, project_status:Value) {
        let (tx,rx)=mpsc::channel();
        let done=Done {op:"generation_status".into(),response:json!({"result":self.status.clone()}),
            status:Some(self.status.clone()),project_status:Some(project_status),project:project.into(),model_root:root.into()};
        tx.send(Ok(done)).unwrap();self.pending=Some(rx);self.pending_op="generation_status".into();
    }
    pub fn candidate_handoff_task(&self, task_id: &str, project: &str, model_root: &str) -> Option<Value> {
        if self.busy() || self.project != project || self.loaded_root != model_root || model_root.is_empty() {
            return None;
        }
        let tasks = self.status.get("tasks")?.as_array()?;
        let mut matches = tasks.iter().filter(|task| s(task, "id") == task_id);
        let task = matches.next()?;
        if matches.next().is_some() { return None; }
        Some(task.clone())
    }

    pub fn start(
        &mut self,
        settings: &Settings,
        mut request: Value,
        project: &str,
        ctx: &egui::Context,
    ) -> Result<(), String> {
        let op = s(&request, "op").to_string();
        if op == "generation_enqueue" && self.config_dirty {
            return Err("模型配置有未保存修改，请先保存后再提交生成".into());
        }
        if self.pending.is_some() {
            if self.pending_op == "generation_status" {
                if op == "generation_status" {
                    return Ok(());
                }
                if self.queued.is_none() {
                    request["model_root"] = json!(settings.model_root);
                    self.queued = Some((request, project.into()));
                    self.message = "已接收操作，正在等待后台刷新完成…".into();
                    self.error = false;
                    ctx.request_repaint();
                    return Ok(());
                }
            }
            return Err("请等待模型队列操作完成".into());
        }
        if !Path::new(&settings.core_executable).is_file() {
            return Err("请先配置自然美型核心程序".into());
        }
        request["model_root"] = json!(settings.model_root);
        if op == "generation_status" {
            request["project"] = json!(project);
        }
        let cfg = settings.clone();
        let scope = project.to_string();
        let repaint = ctx.clone();
        let cancelled = Arc::new(AtomicBool::new(false));
        self.cancel = Some(Arc::clone(&cancelled));
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let result = run_request(&cfg, request, &scope, &cancelled);
            let _ = tx.send(result);
            repaint.request_repaint();
        });
        self.pending = Some(rx);
        self.pending_op = op.clone();
        if op != "generation_status" {
            self.error = false;
            self.message = "正在处理模型任务…".into();
        }
        self.last_poll = Instant::now();
        Ok(())
    }

    pub fn tick(&mut self, settings: &Settings, project: &str, active: bool, ctx: &egui::Context) {
        if self.project != project
            || (!self.loaded_root.is_empty() && self.loaded_root != settings.model_root)
        {
            if self.project != project {
                self.selected_job.clear();
                self.prompt.clear();
            }
            self.status =
                json!({"tasks":[],"lanes":{"local":{"paused":false},"cloud":{"paused":false}}});
            self.response = Value::Null;
            self.claim_tokens.clear();
            self.completion_paths.clear();
            self.completion_failures.clear();
            self.project = project.into();
            self.refresh_project = None;
            self.candidate_handoff = None;
            self.candidate_handoff_rects.clear();
            if self.loaded_root != settings.model_root {
                self.config = Value::Null;
                self.config_dirty = false;
                self.loaded_root.clear();
            }
        }
        let received = self.pending.as_ref().and_then(|rx| match rx.try_recv() {
            Ok(v) => Some(v),
            Err(mpsc::TryRecvError::Disconnected) => Some(Err("模型任务进程意外结束".into())),
            Err(mpsc::TryRecvError::Empty) => None,
        });
        if let Some(result) = received {
            self.pending = None;
            self.pending_op.clear();
            self.cancel = None;
            match result {
                Err(e) => {
                    self.message = e;
                    self.error = true;
                }
                Ok(mut done) => {
                    if done.project != project || done.model_root != settings.model_root {
                        self.message = "项目已切换，未显示另一项目的任务结果".into();
                        return;
                    }
                    if let Some(config) = done.response.pointer("/result/config") {
                        if done.op != "model_config_get" || !self.config_dirty {
                            self.config = config.clone();
                            self.config_dirty = false;
                        }
                        self.loaded_root = done.model_root.clone();
                        if let Some(id) = config.get("default_local").and_then(Value::as_str) {
                            self.local_provider = id.into();
                        }
                        if let Some(id) = config.get("default_cloud").and_then(Value::as_str) {
                            self.cloud_provider = id.into();
                        }
                    }
                    if done.op == "generation_claim"
                        && let (Some(task), Some(token)) = (
                            done.response
                                .pointer("/result/task/id")
                                .and_then(Value::as_str),
                            done.response
                                .pointer("/result/claim_token")
                                .and_then(Value::as_str),
                        )
                    {
                        self.claim_tokens.insert(task.into(), token.into());
                    }
                    redact_tokens(&mut done.response);
                    if done.op != "generation_status" {
                        self.response = done.response;
                    }
                    if let Some(status) = done.status {
                        self.status = status;
                    }
                    if let Some(status) = done.project_status {
                        self.refresh_project = Some((done.project, status));
                    }
                    if done.op != "generation_status" {
                        self.message = match done.op.as_str() {
                            "model_config_get" => "模型配置已加载",
                            "model_config_save" => "模型配置已保存",
                            "model_probe" => {
                                if self
                                    .response
                                    .pointer("/result/ready")
                                    .and_then(Value::as_bool)
                                    == Some(true)
                                {
                                    "配置检查通过"
                                } else {
                                    "配置尚未就绪，请查看检查结果"
                                }
                            }
                            "generation_enqueue" => "任务已提交，完成后自动加入候选",
                            "generation_pause" => "暂停请求已发送，本地运行任务停止后保留为暂停",
                            "generation_resume" => "队列已恢复",
                            "generation_cancel" => "任务取消请求已发送",
                            "generation_retry" => "已创建重试任务",
                            "generation_claim" => "请求文件已准备，可交给 Codex 处理",
                            "generation_complete" => "外部结果已导入候选",
                            "generation_fail" => "已记录外部失败，可按需手动重试",
                            _ => "操作完成",
                        }
                        .into();
                    }
                    self.error = false;
                }
            }
        }
        if self.pending.is_some() {
            ctx.request_repaint_after(Duration::from_millis(100));
            return;
        }
        if let Some((request, scope)) = self.queued.take() {
            if scope == project
                && request.get("model_root").and_then(Value::as_str) == Some(&settings.model_root)
            {
                if let Err(e) = self.start(settings, request, project, ctx) {
                    self.message = e;
                    self.error = true;
                }
            } else {
                self.message = "项目或模型数据目录已切换，未执行旧操作".into();
                self.error = true;
            }
            return;
        }
        let has_tasks = self
            .status
            .get("tasks")
            .and_then(Value::as_array)
            .is_some_and(|tasks| {
                tasks.iter().any(|t| {
                    matches!(
                        s(t, "status"),
                        "queued"
                            | "running"
                            | "waiting_external"
                            | "paused"
                            | "pausing"
                            | "cancelling"
                            | "importing"
                    )
                })
            });
        if active && self.config.is_null() && self.last_poll.elapsed() > Duration::from_secs(2) {
            let _ = self.start(settings, json!({"op":"model_config_get"}), project, ctx);
        } else if !project.is_empty()
            && (active || has_tasks)
            && self.last_poll.elapsed() > Duration::from_secs(2)
        {
            let _ = self.start(settings, json!({"op":"generation_status"}), project, ctx);
        }
        if active || has_tasks {
            ctx.request_repaint_after(Duration::from_millis(500));
        }
    }

    fn submit(&mut self, settings: &Settings, request: Value, project: &str, ctx: &egui::Context) {
        if let Err(e) = self.start(settings, request, project, ctx) {
            self.message = e;
            self.error = true;
        }
    }

    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        settings: &Settings,
        project: &str,
        project_status: &Value,
    ) {
        ui.heading("模型与任务");
        ui.label("局部输入来自已确认计划。生成完成后加入候选，再进行回贴与验收。");
        if self.busy() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("正在更新模型任务…");
            });
        }
        if !self.message.is_empty() {
            ui.colored_label(
                if self.error {
                    egui::Color32::LIGHT_RED
                } else {
                    ui.visuals().text_color()
                },
                &self.message,
            );
        }
        ui.add_enabled_ui(!self.busy(),|ui|{
            ui.horizontal(|ui|{if ui.button("刷新任务").clicked(){self.submit(settings,json!({"op":"generation_status"}),project,ctx);}
if ui.button("游戏优先 · 暂停本地").clicked(){self.submit(settings,json!({"op":"generation_pause","lane":"local"}),project,ctx);}
if ui.button("恢复本地").clicked(){self.submit(settings,json!({"op":"generation_resume","lane":"local"}),project,ctx);}});
            let local_paused=self.status.pointer("/lanes/local/paused").and_then(Value::as_bool).unwrap_or(false);let cloud_paused=self.status.pointer("/lanes/cloud/paused").and_then(Value::as_bool).unwrap_or(false);
            let local_stopping=self.status.get("tasks").and_then(Value::as_array).is_some_and(|tasks|tasks.iter().any(|t|s(t,"lane")=="local"&&matches!(s(t,"status"),"running"|"pausing"|"cancelling")));
            ui.label(format!("全局通道：本地{} · 云端{}",if local_paused&&local_stopping{"正在停止任务"}else if local_paused{"队列已暂停"}else{"可运行"},if cloud_paused{"暂停新任务，已发送请求继续"}else{"可运行"}));
            ui.small("游戏优先只影响本地出图；已开始的本地任务停止后保留，恢复时从头生成。云端与照片编辑继续可用。");
            ui.separator();ui.strong("提交生成");
            let jobs=project_status.get("jobs").and_then(Value::as_array).cloned().unwrap_or_default();
            let selected=jobs.iter().enumerate().find(|(_,j)|s(j,"id")==self.selected_job).map(|(i,j)|super::job_label(j,i)).unwrap_or_else(||"选择已准备的局部输入".into());
            egui::ComboBox::from_id_salt("model-prepared-job").selected_text(selected).width(500.0).show_ui(ui,|ui|{for (i,job) in jobs.iter().enumerate(){ui.selectable_value(&mut self.selected_job,s(job,"id").into(),super::job_label(job,i)).on_hover_text(s(job,"input_path"));}});
            ui.add(egui::TextEdit::multiline(&mut self.prompt).desired_rows(4).desired_width(f32::INFINITY).hint_text("描述本次要改的区域、效果及必须保留的细节"));
            ui.horizontal(|ui|{ui.selectable_value(&mut self.route,"local".into(),"本地 Qwen");ui.selectable_value(&mut self.route,"cloud".into(),"云端 / Codex");ui.selectable_value(&mut self.route,"both".into(),"两路并行");});
            self.provider_picker(ui,"本地配置","model-local-provider",&["qwen_ncnn"],true);
            self.provider_picker(ui,"云端配置","model-cloud-provider",&["openai_images","codex_bridge"],false);
            if let Some(profile)=self.provider(&self.cloud_provider){match s(&profile,"kind"){"openai_images"=>{ui.label(format!("云端实际去向：{} · 模型 {}",s(&profile,"base_url"),s(&profile,"model")));},"codex_bridge"=>{ui.label("云端去向：Codex 内置 Image。此处导出请求文件，由 Codex 生成后导入结果。");},_=>{}}}
            if self.config_dirty{ui.label("模型配置有未保存修改，请先保存配置再提交生成。");}
            if ui.add_enabled(!self.config_dirty&&!project.is_empty()&&!self.selected_job.is_empty()&&!self.prompt.trim().is_empty(),egui::Button::new("提交所选任务")).clicked(){let providers=match self.route.as_str(){"cloud"=>vec![self.cloud_provider.clone()],"both"=>vec![self.local_provider.clone(),self.cloud_provider.clone()],_=>vec![self.local_provider.clone()]};self.submit(settings,json!({"op":"generation_enqueue","project":project,"job_id":self.selected_job,"provider_ids":providers,"prompt":self.prompt,"expected_version":project_status.get("current_version")}),project,ctx);}
            ui.separator();self.tasks_ui(ui,ctx,settings,project);
            ui.separator();egui::CollapsingHeader::new("模型配置").default_open(self.config.is_null()).show(ui,|ui|{self.config_ui(ui,ctx,settings,project);});
            egui::CollapsingHeader::new("技术记录").show(ui,|ui|{ui.monospace(serde_json::to_string_pretty(&self.response).unwrap_or_default());});
        });
    }

    fn provider(&self, id: &str) -> Option<Value> {
        self.config
            .get("providers")
            .and_then(Value::as_array)
            .and_then(|ps| ps.iter().find(|p| s(p, "id") == id))
            .cloned()
    }
    fn provider_picker(
        &mut self,
        ui: &mut egui::Ui,
        label: &str,
        id: &str,
        kinds: &[&str],
        local: bool,
    ) {
        let profiles = self
            .config
            .get("providers")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let selected = if local {
            &mut self.local_provider
        } else {
            &mut self.cloud_provider
        };
        let text = profiles
            .iter()
            .find(|p| s(p, "id") == selected.as_str())
            .map(|p| s(p, "label"))
            .filter(|v| !v.is_empty())
            .unwrap_or("请选择模型配置")
            .to_string();
        ui.horizontal(|ui| {
            ui.label(label);
            egui::ComboBox::from_id_salt(id)
                .selected_text(text)
                .width(360.0)
                .show_ui(ui, |ui| {
                    for p in profiles.iter().filter(|p| kinds.contains(&s(p, "kind"))) {
                        ui.selectable_value(selected, s(p, "id").into(), s(p, "label"));
                    }
                });
        });
    }

    fn config_ui(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        settings: &Settings,
        project: &str,
    ) {
        ui.small(format!("模型数据：{}", settings.model_root));
        if self.config.is_null() {
            if ui.button("加载模型配置").clicked() {
                self.submit(settings, json!({"op":"model_config_get"}), project, ctx);
            }
            return;
        }
        let mut probes = Vec::new();
        let before = self.config.clone();
        if let Some(profiles) = self
            .config
            .get_mut("providers")
            .and_then(Value::as_array_mut)
        {
            for profile in profiles {
                let provider_id = s(profile, "id").to_string();
                let title = if s(profile, "label").is_empty() {
                    provider_id.clone()
                } else {
                    s(profile, "label").into()
                };
                egui::CollapsingHeader::new(title).id_salt(&provider_id).show(ui,|ui|{
                bool_field(ui,profile,"enabled","启用此配置");string_field(ui,profile,"label","显示名称",false,false);
                match s(profile,"kind"){
                    "qwen_ncnn"=>{string_field(ui,profile,"executable","Qwen 程序",true,false);string_field(ui,profile,"model_dir","模型目录",true,true);number_field(ui,profile,"gpu","GPU 编号",0.0,16.0,true);number_field(ui,profile,"steps","步数",1.0,200.0,true);number_field(ui,profile,"cfg","提示词力度",0.0,30.0,false);number_field(ui,profile,"seed","种子",0.0,2147483647.0,true);string_field(ui,profile,"lora_path","LoRA（可选）",true,false);number_field(ui,profile,"lora_scale","LoRA 强度",0.0,3.0,false);number_field(ui,profile,"timeout_seconds","超时秒数",30.0,7200.0,true);},
                    "openai_images"=>{string_field(ui,profile,"base_url","API 地址",false,false);string_field(ui,profile,"model","模型名称",false,false);string_field(ui,profile,"api_key_env","密钥环境变量名",false,false);string_field(ui,profile,"size","输出尺寸",false,false);string_field(ui,profile,"quality","生成质量",false,false);number_field(ui,profile,"timeout_seconds","超时秒数",30.0,7200.0,true);ui.small("仅保存环境变量名称。请求发送至上方 API 地址；不要在此输入原文密钥。");},
                    "codex_bridge"=>{ui.label("导出带输入图与提示词的请求文件，由 Codex 调用内置 Image，再将结果导入当前任务。");},_=>{ui.label("未识别的配置类型");}
                }
                if ui.button("检查已保存配置").clicked(){probes.push(provider_id.clone());}
            });
            }
        }
        if self.config != before {
            self.config_dirty = true;
        }
        if ui.button("保存模型配置").clicked() {
            self.submit(
                settings,
                json!({"op":"model_config_save","config":self.config}),
                project,
                ctx,
            );
        }
        for provider_id in probes {
            self.submit(
                settings,
                json!({"op":"model_probe","provider_id":provider_id}),
                project,
                ctx,
            );
        }
    }

    fn external_failure_request(&self, task_id: &str) -> Option<Value> {
        let token = self.claim_tokens.get(task_id)?;
        let message = self
            .completion_failures
            .get(task_id)
            .map(String::as_str)
            .unwrap_or("")
            .trim();
        Some(json!({
            "op": "generation_fail",
            "task_id": task_id,
            "claim_token": token,
            "code": "external_generation_failed",
            "message": if message.is_empty() { "外部工具未返回可用图片" } else { message },
        }))
    }

    fn tasks_ui(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        settings: &Settings,
        project: &str,
    ) {
        ui.strong("当前项目任务");
        self.candidate_handoff_rects.clear();
        let tasks = self
            .status
            .get("tasks")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if tasks.is_empty() {
            ui.label("尚无生成任务。");
        }
        for (index, task) in tasks.iter().enumerate() {
            let id = s(task, "id");
            let state = s(task, "status");
            let label = task_state(state);
            let kind = s(task, "kind");
            egui::Frame::group(ui.style()).show(ui,|ui|{
                ui.horizontal_wrapped(|ui|{ui.strong(format!("任务{} · {} · {label}",index+1,if kind=="qwen_ncnn"{"本地 Qwen"}else if kind=="codex_bridge"{"Codex Image"}else{"云端 API"}));if matches!(state,"queued"|"running"|"waiting_external"|"paused")&&ui.small_button("取消").clicked(){self.submit(settings,json!({"op":"generation_cancel","task_id":id}),project,ctx);}
if matches!(state,"failed"|"cancelled")&&ui.small_button("重试").clicked(){self.submit(settings,json!({"op":"generation_retry","task_id":id}),project,ctx);}});
                if let Some(progress)=task.get("progress"){
                    if let Some(message)=progress.get("message").and_then(Value::as_str){ui.label(message);}else if let Some(stage)=progress.get("stage").and_then(Value::as_str){ui.label(stage_label(stage));}
                    if let Some(fraction)=progress_fraction(progress){ui.add(egui::ProgressBar::new(fraction).show_percentage());}
                }
                if let Some(error)=task.get("error"){let text=error.get("message").and_then(Value::as_str).or_else(||error.as_str()).unwrap_or("任务失败，请检查配置后重试");ui.colored_label(egui::Color32::LIGHT_RED,text);}
                if task.get("stale").and_then(Value::as_bool)==Some(true){ui.label("母版已变更；候选已保留，回贴前需核对其来源版本。");}
                if kind=="codex_bridge"&&matches!(state,"waiting_external"|"running"){
                    ui.small("重新准备会使上一份请求的回传凭据失效；如果 Codex 正在处理，请等待，或将新请求文件重新交给 Codex。每份凭据有效 1 小时。");
                    if ui.button("准备 Codex 请求文件").clicked(){self.submit(settings,json!({"op":"generation_claim","task_id":id}),project,ctx);}
                    if let Some(path)=task.get("request_path").and_then(Value::as_str){ui.horizontal_wrapped(|ui|{ui.label("请求文件");ui.monospace(path);if ui.small_button("复制位置").clicked(){ui.ctx().copy_text(path.into());}});}
                    let image=self.completion_paths.entry(id.into()).or_default();ui.horizontal(|ui|{ui.label("外部生成结果");ui.add(egui::TextEdit::singleline(image).desired_width(470.0));if ui.button("选择图片…").clicked()&& let Some(p)=rfd::FileDialog::new().pick_file(){*image=p.to_string_lossy().into_owned();}});
                    if ui.add_enabled(self.claim_tokens.contains_key(id)&&!image.is_empty(),egui::Button::new("导入外部结果为候选")).clicked(){let path=image.clone();if let Some(token)=self.claim_tokens.get(id).cloned(){self.submit(settings,json!({"op":"generation_complete","task_id":id,"claim_token":token,"image":path}),project,ctx);}}
                    if self.claim_tokens.contains_key(id) {
                        let reason = self.completion_failures.entry(id.into()).or_default();
                        ui.horizontal(|ui| {
                            ui.label("失败原因（可选）");
                            ui.add(egui::TextEdit::singleline(reason).desired_width(350.0).hint_text("外部工具未返回可用图片"));
                        });
                        if ui.button("记录外部失败").clicked()
                            && let Some(request) = self.external_failure_request(id)
                        {
                            self.submit(settings, request, project, ctx);
                        }
                    }
                }
                if state=="succeeded"{
                    ui.label("结果已加入局部候选；母版保持不变。");
                    let ready=!id.is_empty() && !s(task,"candidate_id").is_empty() && task.get("stale").and_then(Value::as_bool)==Some(false);
                    let button=ui.add_enabled(ready,egui::Button::new("进入此候选的局部回贴"));
                    self.candidate_handoff_rects.insert(id.into(),[button.rect.min.x,button.rect.min.y,button.rect.max.x,button.rect.max.y]);
                    if button.clicked(){self.candidate_handoff=Some(id.into());}
                    ui.small("只选择关联任务和候选，不自动回贴；进入后请为本图选择并核对蒙版。");
                }
            });
            ui.add_space(6.0);
        }
    }
}

fn run_request(
    settings: &Settings,
    request: Value,
    project: &str,
    cancel: &Arc<AtomicBool>,
) -> Result<Done, String> {
    let op = s(&request, "op").to_string();
    let mut response = run_core(settings, &request, cancel)?;
    let mut status = if !project.is_empty() {
        let r = run_core(
            settings,
            &json!({"op":"generation_status","model_root":settings.model_root,"project":project}),
            cancel,
        )?;
        r.get("result").cloned()
    } else {
        response
            .get("result")
            .filter(|value| value.get("lanes").is_some())
            .cloned()
    };
    if let Some(status) = &mut status {
        filter_tasks(status, project);
    }
    if let Some(result) = response.get_mut("result")
        && result.get("tasks").is_some()
    {
        filter_tasks(result, project);
    }
    let project_status = if !project.is_empty() {
        run_core(settings, &json!({"op":"status","project":project}), cancel)
            .ok()
            .and_then(|r| r.get("result").cloned())
    } else {
        None
    };
    Ok(Done {
        op,
        response,
        status,
        project_status,
        project: project.into(),
        model_root: settings.model_root.clone(),
    })
}

pub(super) fn same_project(a: &str, b: &str) -> bool {
    if a.is_empty() || b.is_empty() {
        return false;
    }
    match (
        super::resolved_path(Path::new(a)),
        super::resolved_path(Path::new(b)),
    ) {
        (Ok(a), Ok(b)) => {
            #[cfg(target_os = "windows")]
            {
                a.to_string_lossy()
                    .eq_ignore_ascii_case(&b.to_string_lossy())
            }
            #[cfg(not(target_os = "windows"))]
            {
                a == b
            }
        }
        _ => a == b,
    }
}
fn filter_tasks(value: &mut Value, project: &str) {
    if let Some(tasks) = value.get_mut("tasks").and_then(Value::as_array_mut) {
        tasks.retain(|t| !project.is_empty() && same_project(s(t, "project"), project));
    }
}
fn redact_tokens(value: &mut Value) {
    match value {
        Value::Object(map) => {
            map.remove("claim_token");
            for item in map.values_mut() {
                redact_tokens(item);
            }
        }
        Value::Array(values) => {
            for item in values {
                redact_tokens(item);
            }
        }
        _ => {}
    }
}
fn task_state(state: &str) -> &str {
    match state {
        "queued" => "排队中",
        "running" => "生成中",
        "pausing" => "正在暂停",
        "cancelling" => "正在取消",
        "importing" => "正在导入候选",
        "waiting_external" => "等待 Codex 结果",
        "paused" => "已暂停",
        "cancelled" => "已取消",
        "failed" => "失败",
        "succeeded" => "已完成",
        _ => state,
    }
}
fn progress_fraction(progress: &Value) -> Option<f32> {
    let fraction = progress
        .get("fraction")
        .and_then(Value::as_f64)
        .or_else(|| {
            progress
                .get("percent")
                .and_then(Value::as_f64)
                .map(|p| p / 100.0)
        })
        .or_else(|| {
            let step = progress.get("step")?.as_f64()?;
            let steps = progress.get("steps")?.as_f64()?;
            if steps > 0.0 {
                Some(step / steps)
            } else {
                None
            }
        })?;
    if fraction.is_finite() {
        Some(fraction.clamp(0.0, 1.0) as f32)
    } else {
        None
    }
}
fn stage_label(stage: &str) -> &str {
    match stage {
        "queued" => "等待执行",
        "waiting_external" => "等待 Codex 结果",
        "starting" => "正在启动",
        "loading" | "loading_model" => "正在加载模型",
        "inference" | "generating" => "正在生成",
        "uploading" => "正在上传输入",
        "downloading" => "正在接收结果",
        "importing" => "正在导入候选",
        "completed" | "succeeded" => "已完成",
        _ => stage,
    }
}
fn bool_field(ui: &mut egui::Ui, profile: &mut Value, key: &str, label: &str) {
    let mut value = profile.get(key).and_then(Value::as_bool).unwrap_or(false);
    if ui.checkbox(&mut value, label).changed() {
        profile[key] = json!(value);
    }
}
fn string_field(
    ui: &mut egui::Ui,
    profile: &mut Value,
    key: &str,
    label: &str,
    picker: bool,
    folder: bool,
) {
    let mut value = s(profile, key).to_string();
    let before = value.clone();
    ui.horizontal(|ui| {
        ui.label(label);
        ui.add(egui::TextEdit::singleline(&mut value).desired_width(480.0));
        if picker && ui.button("选择…").clicked() {
            let selected = if folder {
                rfd::FileDialog::new().pick_folder()
            } else {
                rfd::FileDialog::new().pick_file()
            };
            if let Some(p) = selected {
                value = p.to_string_lossy().into_owned();
            }
        }
    });
    if value != before {
        profile[key] = json!(value);
    }
}
fn number_field(
    ui: &mut egui::Ui,
    profile: &mut Value,
    key: &str,
    label: &str,
    min: f64,
    max: f64,
    integer: bool,
) {
    let mut value = profile.get(key).and_then(Value::as_f64).unwrap_or(min);
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(label);
        changed = ui
            .add(
                egui::DragValue::new(&mut value)
                    .range(min..=max)
                    .speed(if integer { 1.0 } else { 0.1 }),
            )
            .changed();
    });
    if changed {
        profile[key] = if integer {
            json!(value.round() as i64)
        } else {
            json!(value)
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn handoff_button_requires_a_completed_nonstale_task_and_only_queues_navigation() {
        for stale in [false,true] {
            let ctx=egui::Context::default();let mut model=ModelPanel::default();
            model.seed_handoff_fixture("p","root",json!([{"id":"t1","project":"p","kind":"codex_bridge",
                "status":"succeeded","stale":stale,"candidate_id":"c1"}]));
            let settings=Settings::default();
            let frame=|model:&mut ModelPanel,events:Vec<egui::Event>| {
                let input=egui::RawInput{screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(1200.,800.))),events,..Default::default()};
                let mut output=ctx.run_ui(input,|ui|model.tasks_ui(ui,&ctx,&settings,"p"));output.textures_delta.clear();
            };
            frame(&mut model,vec![]);let r=model.candidate_handoff_rects["t1"];let pos=egui::pos2((r[0]+r[2])/2.,(r[1]+r[3])/2.);
            let button=|pressed|egui::Event::PointerButton{pos,button:egui::PointerButton::Primary,pressed,modifiers:egui::Modifiers::NONE};
            frame(&mut model,vec![egui::Event::PointerMoved(pos),button(true)]);
            frame(&mut model,vec![button(false)]);
            assert_eq!(model.take_candidate_handoff().as_deref(),if stale {None} else {Some("t1")});
            assert!(model.pending.is_none() && model.queued.is_none());
            assert_eq!(model.status["tasks"][0]["status"],"succeeded");
        }
    }
    #[test]
    fn global_status_is_project_filtered() {
        let mut status = json!({"tasks":[{"id":"a","project":"one"},{"id":"b","project":"two"}],"lanes":{"local":{"paused":true}}});
        filter_tasks(&mut status, "one");
        assert_eq!(status["tasks"].as_array().map(Vec::len), Some(1));
        assert_eq!(status["tasks"][0]["id"], "a");
        assert_eq!(status["lanes"]["local"]["paused"], true);
    }
    #[test]
    fn claim_token_never_enters_inspect_response() {
        let mut value = json!({"result":{"claim_token":"secret","task":{"id":"one"}}});
        redact_tokens(&mut value);
        assert!(value.pointer("/result/claim_token").is_none());
        assert_eq!(
            value.pointer("/result/task/id").and_then(Value::as_str),
            Some("one")
        );
    }
    #[test]
    fn external_failure_requires_claim_and_has_a_safe_default() {
        let mut model = ModelPanel::default();
        assert!(model.external_failure_request("one").is_none());
        model
            .claim_tokens
            .insert("one".into(), "private-claim".into());
        let request = model.external_failure_request("one").expect("claimed task");
        assert_eq!(request["op"], "generation_fail");
        assert_eq!(request["code"], "external_generation_failed");
        assert_eq!(request["message"], "外部工具未返回可用图片");
        model
            .completion_failures
            .insert("one".into(), "  未返回结果  ".into());
        assert_eq!(
            model.external_failure_request("one").expect("claimed task")["message"],
            "未返回结果"
        );
        let mut inspected = request;
        redact_tokens(&mut inspected);
        assert!(inspected.get("claim_token").is_none());
    }
    #[test]
    fn status_poll_does_not_disable_forms() {
        let mut model = ModelPanel::default();
        let (_tx, rx) = mpsc::channel();
        model.pending = Some(rx);
        model.pending_op = "generation_status".into();
        assert!(!model.busy());
        model.queued = Some((
            json!({"op":"generation_pause","lane":"local"}),
            "project".into(),
        ));
        assert!(model.busy());
    }
    #[test]
    fn progress_uses_real_fraction_or_steps() {
        assert_eq!(progress_fraction(&json!({"fraction":0.25})), Some(0.25));
        assert_eq!(progress_fraction(&json!({"percent":75})), Some(0.75));
        assert_eq!(progress_fraction(&json!({"step":3,"steps":12})), Some(0.25));
        assert_eq!(progress_fraction(&json!({"stage":"loading"})), None);
    }
    #[test]
    fn progress_stage_labels_external_wait_and_preserves_unknown() {
        assert_eq!(stage_label("waiting_external"), "等待 Codex 结果");
        assert_eq!(stage_label("provider_specific_detail"), "provider_specific_detail");
    }
}

//! User-chosen lighting starting points, with photo-specific areas kept in the panel.
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};
use super::{check_tones, s, validate_zones};
#[cfg(test)]
#[path = "lighting_templates_live_test.rs"]
mod live_test;
static NEXT: AtomicU64 = AtomicU64::new(1);

/// Identity and dimensions always refer to the same photo revision.
#[derive(Clone, Copy)]
pub(super) struct Photo<'a> {
    project: &'a str,
    base: &'a str,
    dimensions: [u32; 2],
}

impl<'a> Photo<'a> {
    pub(super) fn new(project: &'a str, base: &'a str, dimensions: [u32; 2]) -> Self {
        Self { project, base, dimensions }
    }
}

#[derive(Clone, Copy)]
pub(super) struct GuideInputs<'a> {
    pub texture: Option<&'a egui::TextureHandle>,
    pub authority: Option<&'a Value>,
    pub masks: &'a [(String, String)],
}

#[derive(Default)]
pub struct Panel {
    subject: String, name: String, selected: String, presets: Vec<Value>,
    pending: Option<(String, String, String, String, String, Value)>, message: String,
    pending_guided: Option<([u32;2], Value)>,
    include_template_global: bool,
    pending_include_global: bool,
    guided: Option<Guided>,
    model_snapshot: Option<ModelSnapshot>,
    model_source: Option<(String,String)>,
    pending_model_source: Option<(String,String)>,
    pending_model_source_valid: bool,
    #[cfg(test)] controls: Value,
}
struct ModelSnapshot {
    project: String, base: String, subject: String, selected: String,
    dimensions: [u32;2], zones_identity: Value, global_identity: Value, projection: Value,
    source: (String,String),
}
#[derive(Clone)]
struct Binding { rect: Option<[i32;4]>, mask: String }
struct Guided {
    project: String, base: String, subject: String, preset_id: String, dimensions: [u32;2], authority: Value,
    old_zones: String, old_global: Value, template: Value, bindings: Vec<Binding>,
    selected: usize, start: Option<(egui::Pos2, egui::Rect, usize)>,
    include_global: bool,
    model_source: Option<(String,String)>,
    source_changed: bool,
}
impl Panel {
    fn capture_model_snapshot(&mut self, project:&str, base:&str, dimensions:[u32;2], zones:&str, global:&Value, include_global:bool) {
        let Some((identity,public))=model_zones(zones,dimensions) else { self.model_snapshot=None;return; };
        let Some(source)=self.model_source.clone() else {self.model_snapshot=None;return;};
        if project.is_empty() || base.is_empty() || self.selected.is_empty() || check_tones(global).is_err() {self.model_snapshot=None;return;}
        let subject=self.subject().to_owned();
        let projection=json!({"base_version":base,"subject_kind":subject,"zones":public,
            "global_included":include_global,"global_parameters":if include_global {normalized_tones(global)} else {Value::Null},
            "interpretation":"user_selected_lighting_starting_point_not_current_plan_or_authorization",
            "contains_current_selection_or_mask":false,"protection_is_instruction_only":true,"automatically_applies_edits":false});
        self.model_snapshot=Some(ModelSnapshot{project:project.into(),base:base.into(),subject,selected:self.selected.clone(),dimensions,zones_identity:identity,global_identity:normalized_tones(global),projection,source});
    }
    pub(super) fn sync_model_source(&mut self,source:Option<(String,String)>) {
        if self.model_source!=source {
            self.model_snapshot=None;
            if self.pending.is_some() {self.pending_model_source_valid=false;}
            if let Some(g)=self.guided.as_mut() {g.model_source=None;g.source_changed=true;}
            self.model_source=source;
        }
    }
    pub(super) fn discard_model_snapshot(&mut self) {self.model_snapshot=None;}
    pub(super) fn selected_for_model(&mut self,project:&str,base:&str,dimensions:[u32;2],zones:&str,global:&Value)->Value {
        let Some(snapshot)=self.model_snapshot.as_ref() else {return Value::Null;};
        let valid=snapshot.project==project && snapshot.base==base && snapshot.dimensions==dimensions && self.model_source.as_ref()==Some(&snapshot.source) && snapshot.subject==self.subject() && snapshot.selected==self.selected
            && check_tones(global).is_ok() && snapshot.global_identity==normalized_tones(global)
            && model_zones(zones,dimensions).is_some_and(|(id,_)|id==snapshot.zones_identity);
        if !valid {self.model_snapshot=None;return Value::Null;}
        snapshot.projection.clone()
    }
    pub(super) fn subject(&self) -> &str { if self.subject == "figurine" {"figurine"} else {"portrait"} }
    pub(super) fn guide_active(&self) -> bool {self.guided.is_some()}
    #[cfg(test)]
    pub(super) fn test_subject(&mut self, subject: &str) {self.subject=subject.into();}
    #[cfg(test)]
    pub(super) fn test_guided_in_progress(&mut self) {
        self.guided=Some(Guided::new(Photo::new("project","v1",[100,100]),"portrait","x",json!({"confirmed":true}),"[]",&json!({}),&json!({"global_parameters":{},"zones":[{"id":"face","role":"face","parameters":{}}]})).unwrap());
    }
    fn request(&self, op: &str, project: &str, base: &str) -> Value {
        let root = super::super::settings_path().parent().unwrap_or_else(|| std::path::Path::new(".")).join("personal-presets");
        json!({"op":op,"project":project,"expected_version":base,"library_root":root,"subject_kind":self.subject()})
    }
    pub(super) fn ui(
        &mut self, ui: &mut egui::Ui, photo: Photo<'_>, zones: &mut String,
        global: &mut Value, guide: GuideInputs<'_>, busy: bool,
    ) -> (Option<Value>, bool) {
        let Photo { project, base, dimensions } = photo;
        let authority = guide.authority;
        let mut req=None; let mut changed=false;
        let shown=egui::CollapsingHeader::new("分区光色参数模板").id_salt("lighting-template").show(ui, |ui| {
            if busy {ui.disable();}
            ui.small("保存全局和各分区的光色数值及羽化，不保存照片、区域坐标或蒙版。先在当前照片创建同编号、同角色的分区，再载入参数；不会自动修图。成功套用且项目与母版身份可核验后，获本项目读取授权的自动化可读取这次选用的分区参数起点，不读取个人库列表；起点不是当前确认方案或授权，保护文字不是硬蒙版。修改参数后须重新载入。");
            if self.guided.is_some() {ui.small("画区引导进行中；如需切换模板或主体，请先取消当前引导。");}
            ui.add_enabled_ui(self.guided.is_none(), |ui| {
            let prior=self.subject().to_owned();
            ui.horizontal(|ui| {let portrait=ui.selectable_value(&mut self.subject,"portrait".into(),"真人／Cos");let figurine=ui.selectable_value(&mut self.subject,"figurine".into(),"手办");#[cfg(test)] {let r=portrait.rect;self.controls["portrait"]=json!([r.min.x,r.min.y,r.max.x,r.max.y]);let r=figurine.rect;self.controls["figurine"]=json!([r.min.x,r.min.y,r.max.x,r.max.y]);}#[cfg(not(test))] let _=(portrait,figurine);});
            if prior!=self.subject() {self.presets.clear();self.selected.clear();self.pending=None;self.pending_guided=None;self.pending_include_global=false;self.include_template_global=false;self.guided=None;self.model_snapshot=None;}
            if self.subject()=="figurine" {ui.small("手办用于构图、氛围和调色；保留造型、涂装，不做美型。分类不会自动识别内容。");}
            if ui.button("读取分区模板").clicked() {req=Some(self.request("lighting_template_list",project,base));}
            let global_choice=ui.checkbox(&mut self.include_template_global,"同时载入模板全局光色（替换本面板当前全局）");
            if global_choice.changed() {self.model_snapshot=None;}
            #[cfg(test)] {let r=global_choice.rect;self.controls["include_global"]=json!([r.min.x,r.min.y,r.max.x,r.max.y]);}
            #[cfg(not(test))] let _=global_choice;
            ui.small("默认保留本面板当前全局光色；快速调参是独立草稿，不会自动带入此面板。已采用的效果则属于当前输入图。 ");
            ui.horizontal_wrapped(|ui| {
                let old_selected=self.selected.clone();
                egui::ComboBox::from_id_salt("lighting-template-selection").selected_text(self.presets.iter().find(|p|s(p,"id")==self.selected).map_or("选择模板",|p|s(p,"label"))).show_ui(ui,|ui|{for p in &self.presets {ui.selectable_value(&mut self.selected,s(p,"id").into(),s(p,"label"));}});
                if old_selected!=self.selected {self.model_snapshot=None;}
                let load=ui.add_enabled(!self.selected.is_empty(),egui::Button::new("载入参数" ));
                #[cfg(test)] {let r=load.rect;self.controls["load"]=json!([r.min.x,r.min.y,r.max.x,r.max.y]);}
                if load.clicked() {
                    let mut q=self.request("lighting_template_load",project,base);q["id"]=json!(self.selected);
                    self.pending_guided=None;
                    self.pending_include_global=self.include_template_global;
                    self.pending=Some((project.into(),base.into(),self.subject().into(),self.selected.clone(),zones.clone(),global.clone()));req=Some(q);
                    self.pending_model_source=self.model_source.clone();self.pending_model_source_valid=true;
                }
                let empty=validate_zones(zones,dimensions).ok().and_then(|v|v.as_array().map(|a|a.is_empty())).unwrap_or(false);
                let guide=ui.add_enabled(!self.selected.is_empty() && empty && authority.is_some() && dimensions[0]>=2 && dimensions[1]>=2,egui::Button::new("按模板在本图画区"));
                #[cfg(test)] {let r=guide.rect;self.controls["guide_start"]=json!([r.min.x,r.min.y,r.max.x,r.max.y]);}
                if guide.clicked() {
                    let mut q=self.request("lighting_template_load",project,base);q["id"]=json!(self.selected);
                    self.pending=Some((project.into(),base.into(),self.subject().into(),self.selected.clone(),zones.clone(),global.clone()));
                    self.pending_model_source=self.model_source.clone();self.pending_model_source_valid=true;
                    self.pending_guided=authority.cloned().map(|a|(dimensions,a));req=Some(q);
                    self.pending_include_global=self.include_template_global;
                }
            });
            ui.small("画区引导仅用于当前空分区草稿：逐区在本图画范围，再一次载入参数。已有分区请保留或使用原有载入方式；不会自动创建区域。需先确认本图方案。图像预览不可用时无法画框（包括超出预览尺寸限制）。");
            if let Some(p)=self.presets.iter().find(|p|s(p,"id")==self.selected)
                && let Some(zones)=p.pointer("/template/zones").and_then(Value::as_array)
            {
                for z in zones {let role=super::ZONE_ROLES.iter().find(|(key,_)|*key==s(z,"role")).map_or(s(z,"role"),|(_,label)|*label);ui.small(format!("需在本图建立：{}（编号 {}）",role,s(z,"id")));}
            }
            ui.horizontal_wrapped(|ui| {
                ui.label("模板名称");ui.text_edit_singleline(&mut self.name);
                if ui.add_enabled(!self.name.trim().is_empty(),egui::Button::new("保存当前光色参数")).clicked() {
                    match make_template(global,zones,dimensions) {
                        Ok(t) => {let nanos=SystemTime::now().duration_since(UNIX_EPOCH).map_or(0,|d|d.as_nanos());let id=format!("light-{:x}-{nanos:x}-{:x}",std::process::id(),NEXT.fetch_add(1,Ordering::Relaxed));let mut q=self.request("lighting_template_save",project,base);q["id"]=json!(id);q["label"]=json!(self.name.trim());q["template"]=t;req=Some(q);},
                        Err(e) => self.message=e,
                    }
                }
            });
            });
            if !self.message.is_empty() {ui.label(&self.message);}
            let active_subject=self.subject().to_owned();
            if let Some(g)=self.guided.as_mut() {
                if g.source_changed || g.project!=project || g.base!=base || g.dimensions!=dimensions || g.subject!=active_subject || g.preset_id!=self.selected || authority!=Some(&g.authority) || *zones!=g.old_zones || *global!=g.old_global {
                    ui.colored_label(egui::Color32::LIGHT_RED,"项目、确认方案或光色草稿已变化；引导不能套用，请重新开始。");
                } else {
                    changed=guided_ui(ui,g,guide,zones,global,&mut self.message,#[cfg(test)] &mut self.controls);
                }
                if ui.button("取消画区引导").clicked() {self.guided=None;}
            }
            if changed {
                if let Some(g)=self.guided.as_ref() && g.model_source.is_some() && g.model_source==self.model_source {let include_global=g.include_global;self.capture_model_snapshot(project,base,dimensions,zones,global,include_global);}
                self.guided=None;
            }
        });
        #[cfg(test)] {let r=shown.header_response.rect;self.controls["header"]=json!([r.min.x,r.min.y,r.max.x,r.max.y]);}
        #[cfg(not(test))] let _=shown;
        (req,changed)
    }
    pub fn aborted(&mut self) {self.pending=None;self.pending_guided=None;self.pending_model_source=None;self.pending_model_source_valid=false;self.pending_include_global=false;self.include_template_global=false;}
    #[cfg(test)]
    pub(crate) fn test_pending(&mut self,project:&str,base:&str,id:&str,zones:&str,global:&Value) {
        self.subject="portrait".into();self.selected=id.into();
        self.pending_model_source=self.model_source.clone();self.pending_model_source_valid=true;
        self.pending=Some((project.into(),base.into(),"portrait".into(),id.into(),zones.into(),global.clone()));
    }
    #[cfg(test)]
    fn completed(&mut self, op: &str, response: &Value, photo: Photo<'_>,
                 zones: &mut String, global: &mut Value) -> bool {
        self.completed_with_authority(op, response, photo, zones, global, None)
    }
    pub(super) fn completed_with_authority(
        &mut self, op: &str, response: &Value, photo: Photo<'_>,
        zones: &mut String, global: &mut Value, authority: Option<&Value>,
    ) -> bool {
        let Photo { project, base, dimensions } = photo;
        let r=&response["result"];
        match op {
            "lighting_template_list" if s(r,"subject_kind")==self.subject() => {self.presets=r["presets"].as_array().cloned().unwrap_or_default();self.selected.clear();self.message="已读取当前类别的分区模板。".into();},
            "lighting_template_save" => {let p=&r["preset"]; if s(p,"subject_kind")==self.subject() && !s(p,"id").is_empty() {self.selected=s(p,"id").into();self.presets.push(p.clone());self.message="已保存光色参数，不含照片区域或蒙版。".into();} else {self.message="类别已变化，请重新读取模板。".into();}},
            "lighting_template_load" => {
                let guided=self.pending_guided.take();
                let include_global=std::mem::take(&mut self.pending_include_global);
                self.include_template_global=false;
                let Some(pending)=self.pending.take() else {return false;};let p=&r["preset"];
                if !self.pending_model_source_valid || self.pending_model_source!=self.model_source || pending != (project.into(),base.into(),self.subject().into(),self.selected.clone(),zones.clone(),global.clone()) || s(p,"id")!=pending.3 || s(p,"subject_kind")!=pending.2 {self.message="项目、参数或选择已变化，请重新载入。".into();return false;}
                self.pending_model_source=None;self.pending_model_source_valid=false;
                if let Some((size,expected))=guided {
                    if dimensions!=size || authority!=Some(&expected) || validate_zones(zones,dimensions).ok().and_then(|v|v.as_array().map(|a|!a.is_empty())).unwrap_or(true) {
                        self.message="项目、确认方案或分区草稿已变化，请重新开始。".into();return false;
                    }
                    match Guided::new(photo,&pending.2,&pending.3,expected,zones,global,&p["template"]) {
                        Ok(mut g) => {g.include_global=include_global;g.model_source=self.model_source.clone();self.guided=Some(g);self.message="已读取模板，请逐区在本图画框；照片和光色草稿尚未修改。".into();},
                        Err(e) => self.message=e,
                    }
                    return false;
                }
                match apply_template(&p["template"],zones,dimensions) {
                    Ok((g,z)) => {
                        // The core fills omitted neutral tone parameters and zone defaults.
                        // Compare those semantic values, not spelling or JSON formatting.
                        // Both sides have already passed validate_zones.
                        let chosen_global=if include_global {&g} else {&*global};
                        let changed_global=normalized_tones(global) != normalized_tones(chosen_global);
                        let changed_zones=normalized_zones(zones) != normalized_zones(&z);
                        let changed=changed_global || changed_zones;
                        if changed_global {*global=g;}
                        if changed_zones {*zones=z;}
                        self.capture_model_snapshot(project,base,dimensions,zones,global,include_global);
                        self.message=if include_global {"已载入模板全局与分区参数，保留本图区域及蒙版；尚未修改照片。"} else {"已载入分区参数，保留本面板全局及本图区域、蒙版；尚未修改照片。"}.into();
                        return changed;
                    },
                    Err(e) => self.message=e,
                }
            }, _ => (),
        } false
    }
}
impl Guided {
    fn new(
        photo: Photo<'_>, subject: &str, preset_id: &str, authority: Value,
        zones: &str, global: &Value, template: &Value,
    ) -> Result<Self, String> {
        let Photo { project, base, dimensions } = photo;
        let saved=template.get("zones").and_then(Value::as_array).ok_or("模板分区格式无效")?;
        if saved.is_empty() || saved.len()>12 || dimensions[0]<2 || dimensions[1]<2 {return Err("模板没有可引导的分区，或图片尺寸无效。".into());}
        // Validate every portable field using the same existing schema before
        // retaining the snapshot. These synthetic rectangles never leave this
        // check and are not stored as bindings or displayed as selected areas.
        let mut check=Vec::new();
        for z in saved {
            let mut item=serde_json::Map::new();item.insert("id".into(),z["id"].clone());item.insert("role".into(),z["role"].clone());item.insert("rect".into(),json!([0,0,2,2]));check.push(Value::Object(item));
        }
        apply_template(template,&Value::Array(check).to_string(),dimensions)?;
        Ok(Self{project:project.into(),base:base.into(),subject:subject.into(),preset_id:preset_id.into(),dimensions,authority,old_zones:zones.into(),old_global:global.clone(),template:template.clone(),bindings:vec![Binding{rect:None,mask:String::new()};saved.len()],selected:0,start:None,include_global:false,model_source:None,source_changed:false})
    }
    fn apply(&self,masks:&[(String,String)],zones:&mut String,global:&mut Value) -> Result<(),String> {
        if *zones!=self.old_zones || *global!=self.old_global || validate_zones(zones,self.dimensions)?.as_array().is_none_or(|a|!a.is_empty()) {return Err("现有光色草稿已变化；未套用。".into());}
        let saved=self.template["zones"].as_array().ok_or("模板分区无效")?;
        if saved.len()!=self.bindings.len() {return Err("模板分区无效".into());}
        let mut current=Vec::new();
        for (z,b) in saved.iter().zip(&self.bindings) {
            let rect=b.rect.ok_or("请先为每个分区在本图画框。")?;
            if rect[2]<2 || rect[3]<2 || !super::valid_rect(rect,self.dimensions) {return Err("本图分区范围无效，请重新画框。".into());}
            if !b.mask.is_empty() && !masks.iter().any(|(id,_)|id==&b.mask) {return Err("所选蒙版不属于当前确认方案或母版。".into());}
            let mut item=json!({"id":z["id"],"role":z["role"],"rect":rect});
            if !b.mask.is_empty() {item["mask_id"]=json!(b.mask);}
            current.push(item);
        }
        let (g,z)=apply_template(&self.template,&Value::Array(current).to_string(),self.dimensions)?;
        if self.include_global {*global=g;}*zones=z;Ok(())
    }
}
fn guided_rect(start:egui::Pos2,end:egui::Pos2,image:egui::Rect,dimensions:[u32;2]) -> Option<[i32;4]> {
    if !image.contains(start) || image.width()<=0.0 || image.height()<=0.0 {return None;}
    let map=|p:egui::Pos2| -> (f32,f32) {(((p.x-image.left())/image.width()).clamp(0.0,1.0)*dimensions[0] as f32,((p.y-image.top())/image.height()).clamp(0.0,1.0)*dimensions[1] as f32)};
    let (ax,ay)=map(start);let (bx,by)=map(end);
    let left=ax.min(bx).floor() as i32;let top=ay.min(by).floor() as i32;
    let right=ax.max(bx).ceil() as i32;let bottom=ay.max(by).ceil() as i32;
    let r=[left,top,right-left,bottom-top];(r[2]>=2 && r[3]>=2 && super::valid_rect(r,dimensions)).then_some(r)
}
fn guided_ui(
    ui: &mut egui::Ui, g: &mut Guided, guide: GuideInputs<'_>, zones: &mut String,
    global: &mut Value, message: &mut String, #[cfg(test)] controls: &mut Value,
) -> bool {
    let GuideInputs { texture, masks, .. } = guide;
    let Some(saved) = g.template["zones"].as_array().filter(|zones| {
        zones.len() == g.bindings.len() && g.selected < zones.len()
    }) else {
        *message = "模板分区与当前绑定不一致，请重新载入。".into();
        return false;
    };
    ui.strong("逐区绑定当前照片");
    ui.small("选择分区后在本图拖框；区域与蒙版只用于本图。确认方案的硬保护仍由核心执行。默认保留本面板全局，快速调参草稿不会自动带入；不生成或修改照片。");
    let global_choice=ui.checkbox(&mut g.include_global,"同时载入模板全局光色（替换本面板当前全局）");
    #[cfg(test)] {controls["guided_include_global"]=json!([global_choice.rect.min.x,global_choice.rect.min.y,global_choice.rect.max.x,global_choice.rect.max.y]);}
    #[cfg(not(test))] let _=global_choice;
    for (i,z) in saved.iter().enumerate() {
        let role=super::ZONE_ROLES.iter().find(|(key,_)|*key==s(z,"role")).map_or(s(z,"role"),|(_,label)|*label);
        let b=ui.selectable_label(g.selected==i,format!("{} · {} · {}",s(z,"id"),role,if g.bindings[i].rect.is_some(){"已画区"}else{"待画区"}));
        #[cfg(test)] {controls[format!("zone_{i}")]=json!([b.rect.min.x,b.rect.min.y,b.rect.max.x,b.rect.max.y]);}
        if b.clicked() {g.selected=i;g.start=None;}
    }
    let binding=&mut g.bindings[g.selected];
    let mask_picker=egui::ComboBox::from_id_salt("guided-zone-mask").selected_text(if binding.mask.is_empty(){"不使用分区蒙版"}else{&binding.mask}).show_ui(ui,|ui| {
        ui.selectable_value(&mut binding.mask,String::new(),"不使用分区蒙版");
        for (id,job) in masks {let option=ui.selectable_value(&mut binding.mask,id.clone(),format!("{id} · 任务 {job}"));#[cfg(test)] {controls[format!("guided_mask_option_{id}")]=json!([option.rect.min.x,option.rect.min.y,option.rect.max.x,option.rect.max.y]);}#[cfg(not(test))] let _=option;}
    });
    #[cfg(test)] {controls["guided_mask"]=json!([mask_picker.response.rect.min.x,mask_picker.response.rect.min.y,mask_picker.response.rect.max.x,mask_picker.response.rect.max.y]);}
    #[cfg(not(test))] let _=mask_picker;
    if !binding.mask.is_empty() && !masks.iter().any(|(id,_)|id==&binding.mask) {ui.colored_label(egui::Color32::LIGHT_RED,"蒙版已不属于当前确认方案；请重新选择。");}
    let (r,painter)=ui.allocate_painter(egui::vec2(ui.available_width().max(120.0),320.0),egui::Sense::click_and_drag());
    #[cfg(test)] {controls["canvas"]=json!([r.rect.min.x,r.rect.min.y,r.rect.max.x,r.rect.max.y]);}
    painter.rect_filled(r.rect,3.0,egui::Color32::from_gray(20));
    if let Some(texture)=texture {
        let size=egui::vec2(g.dimensions[0] as f32,g.dimensions[1] as f32);
        let image=egui::Rect::from_center_size(r.rect.center(),size*(r.rect.width()/size.x).min(r.rect.height()/size.y));
        #[cfg(test)] {controls["image"]=json!([image.min.x,image.min.y,image.max.x,image.max.y]);}
        painter.image(texture.id(),image,egui::Rect::from_min_max(egui::Pos2::ZERO,egui::pos2(1.0,1.0)),egui::Color32::WHITE);
        if r.drag_started() {g.start=ui.input(|i|i.pointer.press_origin()).filter(|p|image.contains(*p)).map(|p|(p,image,g.selected));}
        if r.drag_stopped()
            && let (Some((start, was, selected)), Some(end)) = (g.start.take(), r.interact_pointer_pos())
            && was == image && selected == g.selected
            && let Some(rect) = guided_rect(start, end, image, g.dimensions)
        {
            binding.rect = Some(rect);
        }
        if let Some([x,y,w,h])=binding.rect {
            let point=|x:i32,y:i32|image.min+egui::vec2(x as f32/g.dimensions[0] as f32*image.width(),y as f32/g.dimensions[1] as f32*image.height());
            let rect=egui::Rect::from_min_max(point(x,y),point(x+w,y+h));
            painter.rect_stroke(rect,0.0,egui::Stroke::new(2.0,egui::Color32::LIGHT_BLUE),egui::StrokeKind::Inside);
        }
    } else {g.start=None;painter.text(r.rect.center(),egui::Align2::CENTER_CENTER,"当前母版预览不可用；请刷新，超出预览尺寸限制时无法画框",egui::FontId::proportional(14.0),egui::Color32::WHITE);}
    let apply=ui.add_enabled(texture.is_some() && g.bindings.iter().all(|b|b.rect.is_some()),egui::Button::new("套用本图分区参数"));
    #[cfg(test)] {controls["apply"]=json!([apply.rect.min.x,apply.rect.min.y,apply.rect.max.x,apply.rect.max.y]);}
    if apply.clicked() {
        match g.apply(masks,zones,global) {Ok(())=>{*message=if g.include_global {"已套用模板全局与本图分区参数；尚未修改照片。"} else {"已套用本图分区参数，保留本面板全局；尚未修改照片。"}.into();return true;},Err(e)=>*message=e}
    } false
}
// Keep this in step with lighting._zones and retouch._parameters. This is
// only for deciding whether a cached preview becomes stale; core validation
// and rendering remain authoritative.
fn normalized_tones(value:&Value) -> Value {
    let mut out=serde_json::Map::new();
    for (key,_,_,_) in super::TONES {out.insert(key.into(),json!(value.get(key).and_then(Value::as_f64).unwrap_or(0.0)));}
    Value::Object(out)
}
fn normalized_zones(text:&str) -> Option<Value> {
    let mut zones:Value=serde_json::from_str(text).ok()?;
    for zone in zones.as_array_mut()? {
        let obj=zone.as_object_mut()?;
        obj.insert("parameters".into(),normalized_tones(obj.get("parameters").unwrap_or(&Value::Null)));
        let feather=obj.get("feather").and_then(Value::as_f64).unwrap_or(48.0);
        let color=obj.get("color_preservation").and_then(Value::as_f64).unwrap_or(0.9);
        let shape=obj.get("shape").and_then(Value::as_str).unwrap_or("ellipse").to_owned();
        obj.insert("feather".into(),json!(feather));obj.insert("color_preservation".into(),json!(color));obj.insert("shape".into(),json!(shape));
        if let Some(n)=obj.get("mask_feather").and_then(Value::as_f64) {obj.insert("mask_feather".into(),json!(n));}
    }
    Some(zones)
}
// Project only the portable values. IDs are retained solely in the internal
// identity to detect switching/reordering; the shared result uses ordinals.
fn model_zones(text:&str, dimensions:[u32;2])->Option<(Value,Value)> {
    let validated=validate_zones(text,dimensions).ok()?;
    let mut identity=Vec::new();let mut public=Vec::new();
    for (index,z) in validated.as_array()?.iter().enumerate() {
        let portable=json!({"role":z["role"],"parameters":normalized_tones(&z["parameters"]),
            "feather":z.get("feather").and_then(Value::as_f64).unwrap_or(48.0),
            "shape":z.get("shape").and_then(Value::as_str).unwrap_or("ellipse"),
            "color_preservation":z.get("color_preservation").and_then(Value::as_f64).unwrap_or(0.9)});
        identity.push(json!({"id":z["id"],"settings":portable}));
        let mut item=portable;item["ordinal"]=json!(index+1);public.push(item);
    }
    Some((json!(identity),json!(public)))
}
fn make_template(global:&Value,zones:&str,dimensions:[u32;2]) -> Result<Value,String> {
    check_tones(global)?;let values=validate_zones(zones,dimensions)?;let mut out=Vec::new();
    for z in values.as_array().ok_or("分区必须是数组")? {let mut obj=serde_json::Map::new();for key in ["id","role","parameters","feather","shape","color_preservation"] {if let Some(v)=z.get(key) {obj.insert(key.into(),v.clone());}}out.push(Value::Object(obj));}
    Ok(json!({"global_parameters":global,"zones":out}))
}
fn apply_template(template:&Value,zones:&str,dimensions:[u32;2]) -> Result<(Value,String),String> {
    let g=template.get("global_parameters").ok_or("模板缺少全局参数")?.clone();check_tones(&g)?;
    let saved=template.get("zones").and_then(Value::as_array).ok_or("模板分区格式无效")?;
    let current=validate_zones(zones,dimensions)?;let current=current.as_array().ok_or("分区格式无效")?;
    if saved.len()!=current.len() {return Err("请先为本图建立与模板相同编号和角色的所有分区。".into());}
    let mut out=Vec::new();
    for old in current {
        let matches:Vec<_>=saved.iter().filter(|z|s(z,"id")==s(old,"id") && s(z,"role")==s(old,"role")).collect();
        if matches.len()!=1 {return Err("请先为本图建立与模板相同编号和角色的所有分区。".into());}
        let source=matches[0].as_object().ok_or("模板分区格式无效")?;
        if source.keys().any(|k| !["id","role","parameters","feather","shape","color_preservation"].contains(&k.as_str())) {return Err("模板含有不允许的区域数据。".into());}
        let mut result=source.clone();for key in ["rect","mask_id","mask_feather"] {if let Some(v)=old.get(key){result.insert(key.into(),v.clone());}}out.push(Value::Object(result));
    }
    let text=Value::Array(out).to_string();validate_zones(&text,dimensions)?;Ok((g,text))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn model_snapshot_records_successful_noop_and_invalidates_changed_settings() {
        let response:Value=serde_json::from_str(include_str!("../tests/fixtures/lighting-template-real-core-load.json")).unwrap();
        let mut p=Panel::default();p.sync_model_source(Some(("test-project-id".into(),"test-sha".into())));let mut global=json!({"warmth":-0.55});
        let mut zones=json!([{"id":"face","role":"face","rect":[20,10,40,50],"mask_id":"current-mask","parameters":{"shadows":0.2}}]).to_string();
        assert!(p.selected_for_model("project","v1",[128,96],&zones,&global).is_null());
        p.test_pending("project","v1","face",&zones,&global);
        assert!(!p.completed("lighting_template_load",&response,Photo::new("project","v1",[128,96]),&mut zones,&mut global),"semantic no-op keeps preview");
        let out=p.selected_for_model("project","v1",[128,96],&zones,&global);
        assert_eq!(out["global_included"],false);assert!(out["global_parameters"].is_null());assert_eq!(out["zones"][0]["parameters"]["shadows"],0.2);
        assert!(out["zones"][0].get("id").is_none());assert!(out["zones"][0].get("rect").is_none());assert!(!out.to_string().contains("current-mask"));
        let original=zones.clone();let mut changed:Value=serde_json::from_str(&zones).unwrap();changed[0]["rect"]=json!([1,2,33,44]);changed[0]["mask_id"]=json!("next-mask");zones=changed.to_string();
        assert!(!p.selected_for_model("project","v1",[128,96],&zones,&global).is_null());
        changed[0]["parameters"]["shadows"]=json!(0.4);zones=changed.to_string();
        assert!(p.selected_for_model("project","v1",[128,96],&zones,&global).is_null());zones=original;
        assert!(p.selected_for_model("project","v1",[128,96],&zones,&global).is_null());
    }
    #[test] fn source_change_during_load_cannot_apply_even_if_source_returns() {
        let response:Value=serde_json::from_str(include_str!("../tests/fixtures/lighting-template-real-core-load.json")).unwrap();
        let mut p=Panel::default();let mut global=json!({"warmth":-0.55});
        let mut zones=json!([{"id":"face","role":"face","rect":[20,10,40,50],"parameters":{"shadows":0.0}}]).to_string();
        let before=zones.clone();p.sync_model_source(Some(("project-A".into(),"sha-A".into())));p.test_pending("project","v1","face",&zones,&global);
        p.sync_model_source(Some(("project-B".into(),"sha-B".into())));p.sync_model_source(Some(("project-A".into(),"sha-A".into())));
        assert!(!p.completed("lighting_template_load",&response,Photo::new("project","v1",[128,96]),&mut zones,&mut global));
        assert_eq!(zones,before);assert!(p.selected_for_model("project","v1",[128,96],&zones,&global).is_null());
    }
    #[test] fn template_strips_areas_and_rebinds_current_photo() {
        let g=json!({"exposure":0.2});let a=json!([{"id":"face","role":"face","rect":[1,2,30,40],"parameters":{"shadows":0.2},"mask_id":"old","mask_feather":2}]).to_string();
        let t=make_template(&g,&a,[100,100]).unwrap();let text=t.to_string();assert!(!text.contains("rect"));assert!(!text.contains("old"));
        let b=json!([{"id":"face","role":"face","rect":[51,12,30,40],"parameters":{"shadows":0.0},"mask_id":"new"}]).to_string();
        let (_,z)=apply_template(&t,&b,[100,100]).unwrap();let z:Value=serde_json::from_str(&z).unwrap();assert_eq!(z[0]["rect"],json!([51,12,30,40]));assert_eq!(z[0]["mask_id"],"new");assert_eq!(z[0]["parameters"]["shadows"],0.2);
        assert!(apply_template(&t,"[]",[100,100]).is_err());let mut evil=t.clone();evil["zones"][0]["rect"]=json!([1,2,3,4]);assert!(apply_template(&evil,&b,[100,100]).is_err());
    }
    #[test] fn load_requires_current_photo_binding_and_never_exposes_library_operations_to_automation() {
        for op in ["lighting_template_list","lighting_template_save","lighting_template_load"] {assert!(super::super::allowed_fields(op).is_none());}
        let mut p = Panel { subject: "portrait".into(), selected: "s".into(), ..Default::default() };
        let mut zones=json!([{"id":"face","role":"face","rect":[40,10,20,20],"mask_id":"current"}]).to_string();let mut global=json!({"exposure":0.0});
        p.pending=Some(("project".into(),"v1".into(),"portrait".into(),"s".into(),zones.clone(),global.clone()));
        p.pending_model_source_valid=true;
        let response=json!({"result":{"preset":{"id":"s","subject_kind":"portrait","template":{"global_parameters":{"exposure":0.5},"zones":[{"id":"face","role":"face","parameters":{"shadows":0.2}}]}}}});
        assert!(p.completed("lighting_template_load",&response,Photo::new("project","v1",[100,100]),&mut zones,&mut global));
        let z:Value=serde_json::from_str(&zones).unwrap();assert_eq!(z[0]["rect"],json!([40,10,20,20]));assert_eq!(z[0]["mask_id"],"current");assert_eq!(z[0]["parameters"]["shadows"],0.2);assert_eq!(global["exposure"],0.0);
    }
    #[test] fn late_response_does_not_overwrite_edited_or_switched_photo() {
        let mut p = Panel { subject: "portrait".into(), selected: "s".into(), ..Default::default() };
        let g=json!({"exposure":0.0});let mut zones="[]".to_string();let mut current=g.clone();
        p.pending=Some(("project".into(),"v1".into(),"portrait".into(),"s".into(),zones.clone(),g.clone()));
        p.pending_model_source_valid=true;
        let r=json!({"result":{"preset":{"id":"s","subject_kind":"portrait","template":{"global_parameters":{"exposure":0.5},"zones":[]}}}});
        assert!(!p.completed("lighting_template_load",&r,Photo::new("project","v2",[100,100]),&mut zones,&mut current));assert_eq!(current,g);
    }
    #[test] fn template_global_choice_is_explicit_and_noop_does_not_invalidate() {
        let response:Value=serde_json::from_str(include_str!("../tests/fixtures/lighting-template-real-core-load.json")).unwrap();
        let original_zones=json!([{"id":"face","role":"face","rect":[20,10,40,50],"mask_id":"current","parameters":{"shadows":0.2}}]).to_string();
        for (include,global_value,changed,expected) in [(false,-0.55,false,-0.55),(true,-0.55,true,0.0),(true,0.0,false,0.0)] {
            let mut p=Panel::default();let mut zones=original_zones.clone();let mut global=json!({"warmth":global_value});
            p.test_pending("project","v1","face",&zones,&global);p.pending_include_global=include;
            assert_eq!(p.completed("lighting_template_load",&response,Photo::new("project","v1",[100,100]),&mut zones,&mut global),changed);
            assert_eq!(global["warmth"],expected);assert_eq!(zones,original_zones);assert!(!p.pending_include_global);
        }
        let mut p=Panel::default();let mut zones=original_zones.clone();let mut global=json!({"warmth":-0.55});
        p.test_pending("project","v1","face",&zones,&global);p.pending_include_global=true;
        global["warmth"]=json!(-0.4);
        assert!(!p.completed("lighting_template_load",&response,Photo::new("project","v1",[100,100]),&mut zones,&mut global));
        assert_eq!(global["warmth"],-0.4);assert_eq!(zones,original_zones);
    }
    fn guided_template() -> Value {json!({"global_parameters":{"exposure":0.5},"zones":[{"id":"face","role":"face","parameters":{"shadows":0.2}},{"id":"cloth","role":"cloth","parameters":{"saturation":0.1}}]})}
    #[test]
    fn inconsistent_zone_bindings_do_not_overwrite_the_draft() {
        let ctx = egui::Context::default();
        for invalid in ["missing", "mismatch", "selection"] {
            let mut zones = "[]".to_string();
            let mut global = json!({"exposure":0.1});
            let mut g = Guided::new(Photo::new("p", "v1", [200, 100]), "portrait", "preset",
                json!({}), &zones, &global, &guided_template()).unwrap();
            match invalid {
                "missing" => g.template["zones"] = Value::Null,
                "mismatch" => g.bindings.clear(),
                _ => g.selected = g.bindings.len(),
            }
            let mut message = String::new();
            let mut frame = ctx.run_ui(egui::RawInput::default(), |ui| {
                let guide = GuideInputs { texture: None, authority: None, masks: &[] };
                assert!(!guided_ui(ui, &mut g, guide, &mut zones, &mut global,
                    &mut message, &mut json!({})));
            });
            frame.textures_delta.clear();
            assert!(!message.is_empty());
            assert_eq!(zones, "[]");
            assert_eq!(global, json!({"exposure":0.1}));
        }
    }
    #[test] fn guided_frame_uses_half_open_coordinates_and_never_defaults_to_a_zone() {
        let image=egui::Rect::from_min_max(egui::pos2(10.0,20.0),egui::pos2(110.0,70.0));
        assert_eq!(guided_rect(egui::pos2(10.0,20.0),egui::pos2(110.0,70.0),image,[200,100]),Some([0,0,200,100]));
        assert_eq!(guided_rect(egui::pos2(109.0,69.0),egui::pos2(120.0,80.0),image,[200,100]),Some([198,98,2,2]));
        assert_eq!(guided_rect(egui::pos2(0.0,0.0),egui::pos2(30.0,30.0),image,[200,100]),None);
        assert_eq!(guided_rect(egui::pos2(30.0,30.0),egui::pos2(30.0,30.0),image,[200,100]),None);
        let mut z="[]".to_string();let mut global=json!({"exposure":0.0});
        let g=Guided::new(Photo::new("a","v1",[200,100]),"portrait","preset",json!({"authority":"a"}),&z,&global,&guided_template()).unwrap();
        assert!(g.bindings.iter().all(|b|b.rect.is_none()));assert!(g.apply(&[],&mut z,&mut global).is_err());assert_eq!(z,"[]");assert_eq!(global["exposure"],0.0);
    }
    #[test] fn guided_application_checks_all_before_replacing_draft_and_uses_only_new_bindings() {
        for (project,size,face,cloth) in [("a",[200,100],[10,5,20,30],[60,20,90,60]),("b",[100,200],[40,55,20,30],[10,100,80,80])] {
            let mut zones="[]".to_string();let mut global=json!({"exposure":0.0});
            let mut g=Guided::new(Photo::new(project,"v1",size),"portrait","preset",json!({"authority":"a"}),&zones,&global,&guided_template()).unwrap();
            g.bindings[0].rect=Some(face);g.bindings[1].rect=Some(cloth);g.bindings[0].mask="new-mask".into();
            assert!(g.apply(&[],&mut zones,&mut global).is_err());assert_eq!(zones,"[]");assert_eq!(global["exposure"],0.0);
            let valid=vec![("new-mask".to_string(),"job".to_string())];
            let mut changed_global=json!({"exposure":0.2});assert!(g.apply(&valid,&mut zones,&mut changed_global).is_err());assert_eq!(zones,"[]");
            assert!(g.apply(&valid,&mut zones,&mut global).is_ok());let v:Value=serde_json::from_str(&zones).unwrap();
            assert_eq!(v[0]["rect"],json!(face));assert_eq!(v[1]["rect"],json!(cloth));assert_eq!(v[0]["mask_id"],"new-mask");assert_eq!(global["exposure"],0.0);
        }
    }
    #[test] fn guided_async_load_rejects_changed_authority_and_never_changes_photo_draft() {
        let mut p = Panel { subject: "portrait".into(), selected: "s".into(), ..Default::default() };
        let mut zones="[]".to_string();let mut global=json!({"exposure":0.0});
        let request=|p:&mut Panel| {p.pending=Some(("project".into(),"v1".into(),"portrait".into(),"s".into(),"[]".into(),json!({"exposure":0.0})));p.pending_model_source_valid=true;p.pending_guided=Some(([200,100],json!({"authority":"old"})));};
        let r=json!({"result":{"preset":{"id":"s","subject_kind":"portrait","template":guided_template()}}});
        request(&mut p);assert!(!p.completed_with_authority("lighting_template_load",&r,Photo::new("project","v1",[200,100]),&mut zones,&mut global,Some(&json!({"authority":"new"}))));assert!(p.guided.is_none());
        request(&mut p);assert!(!p.completed_with_authority("lighting_template_load",&r,Photo::new("project","v1",[200,100]),&mut zones,&mut global,Some(&json!({"authority":"old"}))));assert!(p.guided.is_some());assert_eq!(zones,"[]");assert_eq!(global["exposure"],0.0);
    }
    #[test] fn guided_default_portrait_works_with_real_egui_drag_and_click() {
        let ctx=egui::Context::default();ctx.global_style_mut(|style|style.animation_time=0.0);
        let mut p = Panel { selected: "s".into(), ..Default::default() };
        let texture=ctx.load_texture("guided-test",egui::ColorImage::filled([200,100],egui::Color32::WHITE),egui::TextureOptions::LINEAR);
        let authority=json!({"authority":"old"});let mut zones="[]".to_string();let mut global=json!({"exposure":0.0});
        p.presets.push(json!({"id":"s","label":"测试模板","subject_kind":"portrait","template":guided_template()}));
        let frame=|p:&mut Panel,z:&mut String,g:&mut Value,events:Vec<egui::Event>| -> (Option<Value>,bool) {
            let input=egui::RawInput{screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(1200.0,1800.0))),events,..Default::default()};let mut outcome=(None,false);
            let mut output=ctx.run_ui(input,|ui|{outcome=p.ui(
                ui, Photo::new("project","v1",[200,100]), z, g,
                GuideInputs { texture: Some(&texture), authority: Some(&authority), masks: &[] }, false,
            );});output.textures_delta.clear();outcome
        };
        let point=|p:&Panel,key:&str| {let r=p.controls[key].as_array().expect("visible control");egui::pos2(((r[0].as_f64().unwrap()+r[2].as_f64().unwrap())/2.0) as f32,((r[1].as_f64().unwrap()+r[3].as_f64().unwrap())/2.0) as f32)};
        let mouse=|pos,pressed|egui::Event::PointerButton{pos,button:egui::PointerButton::Primary,pressed,modifiers:egui::Modifiers::NONE};
        frame(&mut p,&mut zones,&mut global,vec![]);let header=point(&p,"header");
        frame(&mut p,&mut zones,&mut global,vec![egui::Event::PointerMoved(header),mouse(header,true)]);frame(&mut p,&mut zones,&mut global,vec![mouse(header,false)]);
        frame(&mut p,&mut zones,&mut global,vec![]);let begin=point(&p,"guide_start");
        frame(&mut p,&mut zones,&mut global,vec![egui::Event::PointerMoved(begin),mouse(begin,true)]);
        let request=frame(&mut p,&mut zones,&mut global,vec![mouse(begin,false)]).0.unwrap_or_else(||panic!("guide button must load selected template, bounds {:?}, selected {}, pending {:?}",p.controls["guide_start"],p.selected,p.pending));
        assert_eq!(request["op"],"lighting_template_load");assert_eq!(request["subject_kind"],"portrait");assert_eq!(request["id"],"s");assert_eq!(zones,"[]");assert_eq!(global["exposure"],0.0);
        let response=json!({"result":{"preset":{"id":"s","subject_kind":"portrait","template":guided_template()}}});
        assert!(!p.completed_with_authority("lighting_template_load",&response,Photo::new("project","v1",[200,100]),&mut zones,&mut global,Some(&authority)));assert_eq!(zones,"[]");assert_eq!(global["exposure"],0.0);
        frame(&mut p,&mut zones,&mut global,vec![]);let image=p.controls["image"].as_array().expect("default portrait guide visible");
        let left=image[0].as_f64().unwrap() as f32;let top=image[1].as_f64().unwrap() as f32;let right=image[2].as_f64().unwrap() as f32;let bottom=image[3].as_f64().unwrap() as f32;
        let a=egui::pos2(left+(right-left)*0.1,top+(bottom-top)*0.1);let b=egui::pos2(left+(right-left)*0.3,top+(bottom-top)*0.4);
        frame(&mut p,&mut zones,&mut global,vec![egui::Event::PointerMoved(a),mouse(a,true)]);frame(&mut p,&mut zones,&mut global,vec![egui::Event::PointerMoved(b)]);frame(&mut p,&mut zones,&mut global,vec![mouse(b,false)]);
        let first=p.guided.as_ref().unwrap().bindings[0].rect;assert!(first.is_some());assert_eq!(zones,"[]");
        let retry=point(&p,"guide_start");frame(&mut p,&mut zones,&mut global,vec![egui::Event::PointerMoved(retry),mouse(retry,true)]);
        assert!(frame(&mut p,&mut zones,&mut global,vec![mouse(retry,false)]).0.is_none());assert_eq!(p.guided.as_ref().unwrap().bindings[0].rect,first);
        let figurine=point(&p,"figurine");frame(&mut p,&mut zones,&mut global,vec![egui::Event::PointerMoved(figurine),mouse(figurine,true)]);
        assert!(frame(&mut p,&mut zones,&mut global,vec![mouse(figurine,false)]).0.is_none());assert_eq!(p.subject(),"portrait");assert_eq!(p.guided.as_ref().unwrap().bindings[0].rect,first);
        let second=point(&p,"zone_1");frame(&mut p,&mut zones,&mut global,vec![egui::Event::PointerMoved(second),mouse(second,true)]);frame(&mut p,&mut zones,&mut global,vec![mouse(second,false)]);
        let c=egui::pos2(left+(right-left)*0.5,top+(bottom-top)*0.5);let d=egui::pos2(left+(right-left)*0.9,top+(bottom-top)*0.9);
        frame(&mut p,&mut zones,&mut global,vec![egui::Event::PointerMoved(c),mouse(c,true)]);frame(&mut p,&mut zones,&mut global,vec![egui::Event::PointerMoved(d)]);frame(&mut p,&mut zones,&mut global,vec![mouse(d,false)]);
        assert!(p.guided.as_ref().unwrap().bindings[1].rect.is_some());assert_eq!(zones,"[]");let apply=point(&p,"apply");
        frame(&mut p,&mut zones,&mut global,vec![egui::Event::PointerMoved(apply),mouse(apply,true)]);assert!(frame(&mut p,&mut zones,&mut global,vec![mouse(apply,false)]).1);
        let result:Value=serde_json::from_str(&zones).unwrap();assert_eq!(result.as_array().unwrap().len(),2);assert_eq!(global["exposure"],0.0);assert!(p.guided.is_none());
        frame(&mut p,&mut zones,&mut global,vec![]);let blocked=point(&p,"guide_start");frame(&mut p,&mut zones,&mut global,vec![egui::Event::PointerMoved(blocked),mouse(blocked,true)]);
        assert!(frame(&mut p,&mut zones,&mut global,vec![mouse(blocked,false)]).0.is_none());assert!(p.guided.is_none());assert_eq!(serde_json::from_str::<Value>(&zones).unwrap(),result);
    }
}

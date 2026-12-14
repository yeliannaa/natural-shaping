//! Opt-in UI test using a response captured from a real frozen core.
//! The core and its synthetic library are invoked separately, not here.
use super::*;

struct Harness {
    ctx: egui::Context,
    panel: Panel,
    texture: egui::TextureHandle,
    authority: Value,
    zones: String,
    global: Value,
    masks: Vec<(String, String)>,
}

impl Harness {
    fn new(response: &Value) -> Self {
        let ctx=egui::Context::default();
        ctx.global_style_mut(|style|style.animation_time=0.0);
        let texture=ctx.load_texture("live-template-synthetic",egui::ColorImage::filled([128,96],egui::Color32::WHITE),egui::TextureOptions::LINEAR);
        let mut panel=Panel::default();
        panel.sync_model_source(Some(("test-project-id".into(),"test-source-sha".into())));
        panel.selected="face".into();
        panel.presets.push(response["result"]["preset"].clone());
        Self {ctx,panel,texture,authority:json!({"synthetic_authority":"confirmed"}),zones:"[]".into(),
            global:json!({"warmth":-0.55}),masks:vec![("current-mask".into(),"current-job".into())]}
    }
    fn frame(&mut self, events: Vec<egui::Event>) -> (Option<Value>,bool) {
        let input=egui::RawInput{screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(1200.0,1800.0))),events,..Default::default()};
        let mut result=(None,false);
        let mut output=self.ctx.run_ui(input,|ui| {
            result = self.panel.ui(
                ui, Photo::new("synthetic-project", "v1", [128, 96]), &mut self.zones, &mut self.global,
                GuideInputs { texture: Some(&self.texture), authority: Some(&self.authority), masks: &self.masks },
                false,
            );
        });
        output.textures_delta.clear();
        result
    }
    fn point(&self,key: &str) -> egui::Pos2 {
        let r=self.panel.controls[key].as_array().unwrap_or_else(||panic!("missing visible control {key}"));
        egui::pos2(((r[0].as_f64().unwrap()+r[2].as_f64().unwrap())/2.0) as f32,
            ((r[1].as_f64().unwrap()+r[3].as_f64().unwrap())/2.0) as f32)
    }
    fn mouse(pos:egui::Pos2,pressed:bool) -> egui::Event {
        egui::Event::PointerButton{pos,button:egui::PointerButton::Primary,pressed,modifiers:egui::Modifiers::NONE}
    }
    fn click(&mut self,key:&str) -> (Option<Value>,bool) {
        let p=self.point(key);
        self.frame(vec![egui::Event::PointerMoved(p),Self::mouse(p,true)]);
        self.frame(vec![Self::mouse(p,false)])
    }
}

#[test]
#[ignore = "requires NATURAL_SHAPING_TEST_LIGHTING_RESPONSE pointing to a captured real frozen-core response"]
fn real_core_response_egui_keeps_current_global_unless_explicitly_selected() {
    let path=std::env::var_os("NATURAL_SHAPING_TEST_LIGHTING_RESPONSE")
        .expect("set NATURAL_SHAPING_TEST_LIGHTING_RESPONSE to the real frozen-core JSON response");
    let response:Value=serde_json::from_slice(&std::fs::read(path).expect("read real frozen-core response"))
        .expect("parse real frozen-core response");
    let preset=&response["result"]["preset"];
    assert_eq!(preset["id"],"face");assert_eq!(preset["subject_kind"],"portrait");
    assert_eq!(preset["template"]["global_parameters"]["warmth"],0.0);
    assert_eq!(preset["template"]["zones"][0]["parameters"]["shadows"],0.2);
    assert!(preset["template"]["zones"][0].get("rect").is_none());
    assert!(preset["template"]["zones"][0].get("mask_id").is_none());

    for (include_global,source_changed) in [(false,false),(true,false),(false,true)] {
        let mut h=Harness::new(&response);
        h.frame(vec![]);h.click("header");h.frame(vec![]);
        let (request,_)=h.click("guide_start");
        let request=request.expect("explicit guide click must load the template");
        assert_eq!(request["op"],"lighting_template_load");
        assert_eq!(request["project"],"synthetic-project");
        assert_eq!(request["expected_version"],"v1");
        assert_eq!(request["subject_kind"],"portrait");assert_eq!(request["id"],"face");
        assert_eq!(h.zones,"[]");assert_eq!(h.global["warmth"],-0.55);
        assert!(!h.panel.completed_with_authority("lighting_template_load",&response,Photo::new("synthetic-project","v1",[128,96]),
            &mut h.zones,&mut h.global,Some(&h.authority)));
        assert!(h.panel.selected_for_model("synthetic-project","v1",[128,96],&h.zones,&h.global).is_null(),"reading template or starting guide is not an application");
        h.frame(vec![]);
        assert!(h.panel.guided.is_some());
        if source_changed {
            h.panel.sync_model_source(Some(("another-project-id".into(),"another-sha".into())));
            h.panel.sync_model_source(Some(("test-project-id".into(),"test-source-sha".into())));
            h.frame(vec![]);
            assert!(h.panel.guided.as_ref().unwrap().source_changed);
            assert_eq!(h.zones,"[]");assert_eq!(h.global["warmth"],-0.55);
            assert!(h.panel.selected_for_model("synthetic-project","v1",[128,96],&h.zones,&h.global).is_null());
            continue;
        }
        if include_global {
            h.click("guided_include_global");
            assert!(h.panel.guided.as_ref().unwrap().include_global,"checkbox must select template global");
        } else {
            assert!(!h.panel.guided.as_ref().unwrap().include_global,"current global must be default");
        }

        h.click("guided_mask");h.frame(vec![]);h.click("guided_mask_option_current-mask");h.frame(vec![]);
        assert_eq!(h.panel.guided.as_ref().unwrap().bindings[0].mask,"current-mask");
        let image=h.panel.controls["image"].as_array().expect("source canvas must be visible");
        let left=image[0].as_f64().unwrap() as f32;let top=image[1].as_f64().unwrap() as f32;
        let right=image[2].as_f64().unwrap() as f32;let bottom=image[3].as_f64().unwrap() as f32;
        let start=egui::pos2(left+(right-left)*0.2,top+(bottom-top)*0.2);
        let end=egui::pos2(left+(right-left)*0.6,top+(bottom-top)*0.6);
        h.frame(vec![egui::Event::PointerMoved(start),Harness::mouse(start,true)]);
        h.frame(vec![egui::Event::PointerMoved(end)]);h.frame(vec![Harness::mouse(end,false)]);
        let current_rect=h.panel.guided.as_ref().unwrap().bindings[0].rect.expect("actual drag creates current-photo rectangle");
        assert!(current_rect[2]>=2 && current_rect[3]>=2);
        assert_eq!(h.zones,"[]");assert_eq!(h.global["warmth"],-0.55);
        assert!(h.click("apply").1,"explicit click applies the bound template");
        let zones:Value=serde_json::from_str(&h.zones).unwrap();
        assert_eq!(zones[0]["id"],"face");assert_eq!(zones[0]["role"],"face");
        assert_eq!(zones[0]["rect"],json!(current_rect));assert_eq!(zones[0]["mask_id"],"current-mask");
        assert_eq!(zones[0]["parameters"]["shadows"],0.2);
        assert_eq!(h.global["warmth"],if include_global {json!(0.0)} else {json!(-0.55)});
        assert!(h.panel.guided.is_none());
        let selected=h.panel.selected_for_model("synthetic-project","v1",[128,96],&h.zones,&h.global);
        assert_eq!(selected["global_included"],include_global);
        assert_eq!(selected["global_parameters"].is_null(),!include_global);
        assert_eq!(selected["zones"][0]["parameters"]["shadows"],0.2);
        assert!(selected["zones"][0].get("id").is_none());
        assert!(selected["zones"][0].get("rect").is_none());
        assert!(!selected.to_string().contains("current-mask"));
        // Actual egui checkbox A -> B -> A without an intervening inspect:
        // user changes the global-loading choice and must reload to share again.
        h.frame(vec![]);h.click("include_global");h.click("include_global");
        assert!(h.panel.selected_for_model("synthetic-project","v1",[128,96],&h.zones,&h.global).is_null());
    }
}

#[test]
#[ignore = "requires NATURAL_SHAPING_TEST_LIGHTING_RESPONSE pointing to a captured real frozen-core response"]
fn real_core_response_egui_existing_zones_preserve_or_explicitly_replace_global() {
    let path=std::env::var_os("NATURAL_SHAPING_TEST_LIGHTING_RESPONSE")
        .expect("set NATURAL_SHAPING_TEST_LIGHTING_RESPONSE to the real frozen-core JSON response");
    let response:Value=serde_json::from_slice(&std::fs::read(path).expect("read real frozen-core response"))
        .expect("parse real frozen-core response");
    assert_eq!(response["result"]["preset"]["id"],"face");
    assert_eq!(response["result"]["preset"]["template"]["global_parameters"]["warmth"],0.0);
    assert_eq!(response["result"]["preset"]["template"]["zones"][0]["parameters"]["shadows"],0.2);
    for include_global in [false,true] {
        let mut h=Harness::new(&response);
        h.zones=json!([{"id":"face","role":"face","rect":[10,12,30,40],"parameters":{"shadows":0.0},"mask_id":"current-mask"}]).to_string();
        h.frame(vec![]);h.click("header");h.frame(vec![]);
        assert!(!h.panel.include_template_global,"preserving panel global must be the default");
        if include_global {
            h.click("include_global");
            assert!(h.panel.include_template_global,"checkbox must select the template global");
        }
        let (request,_)=h.click("load");
        let request=request.expect("explicit button must load the template");
        assert_eq!(request["op"],"lighting_template_load");assert_eq!(request["id"],"face");
        assert_eq!(request["subject_kind"],"portrait");assert_eq!(request["project"],"synthetic-project");
        assert_eq!(request["expected_version"],"v1");
        assert_eq!(h.global["warmth"],-0.55);
        assert!(h.panel.completed_with_authority("lighting_template_load",&response,Photo::new("synthetic-project","v1",[128,96]),
            &mut h.zones,&mut h.global,None));
        let zones:Value=serde_json::from_str(&h.zones).unwrap();
        assert_eq!(zones[0]["rect"],json!([10,12,30,40]));
        assert_eq!(zones[0]["mask_id"],"current-mask");
        assert_eq!(zones[0]["parameters"]["shadows"],0.2);
        assert_eq!(h.global["warmth"],if include_global {json!(0.0)} else {json!(-0.55)});
        let selected=h.panel.selected_for_model("synthetic-project","v1",[128,96],&h.zones,&h.global);
        assert_eq!(selected["global_included"],include_global);
        assert_eq!(selected["global_parameters"].is_null(),!include_global);
        assert_eq!(selected["zones"][0]["parameters"]["shadows"],0.2);
        h.frame(vec![]);h.click("figurine");h.click("portrait");
        assert!(h.panel.selected_for_model("synthetic-project","v1",[128,96],&h.zones,&h.global).is_null(),"subject A-B-A must not revive selected snapshot");
    }
}

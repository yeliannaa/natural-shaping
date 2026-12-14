//! Request/response consistency for a single patch-preview operation.
use serde_json::{Value, json};

fn text<'a>(v: &'a Value, key: &str) -> &'a str { v.get(key).and_then(Value::as_str).unwrap_or("") }
fn number(v: Option<&Value>, default: f64, min: f64, max: f64) -> Option<f64> {
    let n = match v { None => default, Some(v) => v.as_f64()? };
    (n.is_finite() && n >= min && n <= max).then_some(n)
}
pub(crate) fn normalized(request: &Value) -> Option<Value> {
    if text(request, "op") != "patch_preview" || text(request,"project").is_empty() || text(request,"expected_version").is_empty() { return None; }
    let kind = match request.get("repair_kind") {
        None | Some(Value::Null) => "",
        Some(v) => match v.as_str()? {
            k @ ("strand" | "sample" | "fine_light" | "soft_print" | "pattern" | "two_tone" | "chroma" | "gloss" | "relight" | "sheer" | "fabric_light" | "lettering") => k,
            _ => return None,
        },
    };
    let local = matches!(kind, "strand" | "sample" | "fine_light" | "soft_print");
    if local {
        if request.get("candidate_id") != Some(&Value::Null) { return None; }
    } else if text(request,"candidate_id").is_empty() { return None; }
    let mask = request.get("mask_id").unwrap_or(&Value::Null);
    let mut alignment = serde_json::Map::new(); let mut tone = serde_json::Map::new();
    let a=request.get("alignment").filter(|v|!v.is_null()); let t=request.get("tone").filter(|v|!v.is_null());
    if a.is_some_and(|v|v.as_object().is_none_or(|o|o.keys().any(|k|!matches!(k.as_str(),"dx"|"dy"|"scale")))) || t.is_some_and(|v|v.as_object().is_none_or(|o|o.keys().any(|k|!matches!(k.as_str(),"enabled"|"strength"|"max_shift")))) {return None;}
    for (key,default,min,max) in [("dx",0.,-4096.,4096.),("dy",0.,-4096.,4096.),("scale",1.,0.8,1.25)] {alignment.insert(key.into(),json!(number(a.and_then(|v|v.get(key)),default,min,max)?));}
    let enabled=match t.and_then(|v|v.get("enabled")) {None=>false,Some(v)=>v.as_bool()?};tone.insert("enabled".into(),json!(enabled));
    for (key,default,min,max) in [("strength",0.5,0.,1.),("max_shift",16.,0.,32.)] {tone.insert(key.into(),json!(number(t.and_then(|v|v.get(key)),default,min,max)?));}
    let adaptive = match request.get("adaptive") { None => false, Some(v) => v.as_bool()? };
    let automatic = adaptive && t.is_none();
    let detail = match request.get("detail_mode") { None => false, Some(v) => v.as_bool()? };
    if (detail && !automatic) || (!kind.is_empty() && (!automatic || detail || text(request,"mask_id").is_empty())) {return None;}
    if local && (alignment["dx"]!=0.0 || alignment["dy"]!=0.0 || alignment["scale"]!=1.0) {return None;}
    if kind == "sample" {
        let xy = request.get("sample_offset")?.as_array()?;
        if xy.len()!=2 || xy.iter().any(|v|v.as_i64().is_none_or(|z|!(-65535..=65535).contains(&z)))
            || xy.iter().all(|v|v.as_i64()==Some(0)) {return None;}
    } else if !request["sample_offset"].is_null() {return None;}
    if !request["repair_cores"].is_null() {
        let boxes = serde_json::from_value::<Vec<[u32;4]>>(request["repair_cores"].clone()).ok()?;
        if !detail || !(1..=128).contains(&boxes.len()) || boxes.iter().any(|r|!(1..=256).contains(&r[2]) || !(1..=256).contains(&r[3])) {return None;}
    }
    let mut result = json!({"alignment":alignment,"tone":tone,"mask_id":mask,"feather":number(request.get("feather"),0.,0.,256.)?,"opacity":number(request.get("opacity"),1.,0.,1.)?});
    if adaptive {
        result["adaptive"] = json!(true);
        if kind.is_empty() {result["auto_exposure"] = json!(automatic);}
        else {
            result["repair_kind"] = json!(kind);
            result["sample_offset"] = request["sample_offset"].clone();
        }
        if detail {
            result["detail_mode"] = json!(true);
            if !request["repair_cores"].is_null() {result["repair_cores"] = request["repair_cores"].clone();}
        }
        if automatic {
            result["tone"] = json!({"enabled":true, "strength":1.0, "max_shift":32.0});
        }
    }
    Some(result)
}
fn number_equal(a: &Value,b: &Value)->bool { a.as_f64().zip(b.as_f64()).is_some_and(|(x,y)|x.is_finite() && x==y) }
pub(crate) fn matches(request: &Value, response: &Value, status: &Value) -> bool {
    let Some(n)=normalized(request) else {return false}; let v=&response["result"]["version"];let r=&response["result"]["report"];let p=&v["parameters"];
    let base=text(request,"expected_version"); let cand=text(request,"candidate_id");
    if text(status,"current_version")!=base || text(v,"parent_id")!=base || text(v,"candidate_id")!=cand || text(v,"id").is_empty() || text(r,"id").is_empty() || text(r,"version_id")!=text(v,"id") || text(r,"reference_version")!=base || text(&v["image"],"sha256").is_empty() || text(r,"version_sha256")!=text(&v["image"],"sha256") || response["result"].get("mask_id")!=Some(&n["mask_id"]) || p.get("mask_id")!=Some(&n["mask_id"]) {return false;}
    let Some(versions)=status.get("versions").and_then(Value::as_array) else {return false};
    let Some(b)=versions.iter().find(|x|text(x,"id")==base) else {return false};
    if text(&b["image"],"sha256").is_empty() || text(r,"reference_sha256")!=text(&b["image"],"sha256") {return false;}
    let Some(staged)=versions.iter().find(|x|text(x,"id")==text(v,"id")) else {return false};
    if text(&staged["image"],"sha256")!=text(&v["image"],"sha256") || text(staged,"parent_id")!=base || text(staged,"candidate_id")!=cand {return false;}
    for key in ["feather","opacity"] {if !number_equal(&n[key],&p[key]) {return false;}}
    for key in ["dx","dy","scale"] {if !number_equal(&n["alignment"][key],&p["alignment"][key]) {return false;}}
    if n.get("adaptive") != p.get("adaptive") { return false; }
    if v.get("candidate_id") != request.get("candidate_id") || staged.get("candidate_id") != request.get("candidate_id") { return false; }
    for key in ["repair_kind","sample_offset","detail_mode","repair_cores"] {
        if n.get(key)!=p.get(key) || staged["parameters"].get(key)!=p.get(key) {return false;}
    }
    if n["adaptive"] == true && (p["local"].get("auto_exposure") != n.get("auto_exposure")
        || p["local"] != response["result"]["diagnostics"]["adaptive"]
        || staged["parameters"]["local"] != p["local"]
        || staged["parameters"]["adaptive"] != true) { return false; }
    if n["adaptive"] == true {
        let local = &p["local"];
        if let Some(kind)=n.get("repair_kind") {
            if local["method"]!="material_v4" || local.get("kind")!=Some(kind) {return false;}
            if kind=="sample" && local["components"].as_array().is_none_or(|c| c.is_empty() ||
                c.iter().any(|x| x["sample_offset"]!=n["sample_offset"])) {return false;}
        } else if local["method"] != (if n["detail_mode"]==true {"detail_v3"} else {"local_v2"}) {return false;}
        if staged["parameters"]!=*p {return false;}
    }
    if n["tone"]["enabled"]!=p["tone"]["enabled"] {return false;}
    for key in ["strength","max_shift"] {if !number_equal(&n["tone"][key],&p["tone"][key]) {return false;}}
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_tone_and_request_modes() {
        let mut req = json!({"op":"patch_preview","project":"p","candidate_id":"c","expected_version":"v","adaptive":true});
        let q = normalized(&req).unwrap();
        assert_eq!(q["tone"]["enabled"], true);
        assert_eq!(q["tone"]["strength"], 1.0);
        assert_eq!(q["tone"]["max_shift"], 32.0);
        req["tone"] = json!({"enabled":false});
        assert_eq!(normalized(&req).unwrap()["auto_exposure"], false);
        req["adaptive"] = json!("true");
        assert!(normalized(&req).is_none());
    }

    #[test]
    fn material_requests_require_the_correct_source_and_intent() {
        let req = json!({"op":"patch_preview","project":"p","expected_version":"v","mask_id":"m",
                         "adaptive":true,"candidate_id":null,"repair_kind":"strand"});
        assert_eq!(normalized(&req).unwrap()["repair_kind"], "strand");
        for (k,v) in [("candidate_id",json!("external")),("sample_offset",json!([2,1])),
            ("detail_mode",json!(true)),("tone",json!({})),("alignment",json!({"dx":2})),
            ("mask_id",Value::Null),("repair_kind",json!("gloss")),("repair_kind",json!("sample"))] {
            let mut bad=req.clone(); bad[k]=v;
            assert!(normalized(&bad).is_none(),"{k}");
        }
        let mut sample=req;
        sample["repair_kind"]=json!("sample");
        sample["sample_offset"]=json!([2,-5]);
        assert!(normalized(&sample).is_some());
        for z in [json!([0,0]),json!([true,1]),json!([2]),json!([-65536,2])] {
            sample["sample_offset"]=z;
            assert!(normalized(&sample).is_none());
        }
    }
    #[test]
    #[ignore = "requires NS_ADAPTIVE_PAIRS from real CLI outputs"]
    fn verify_adaptive_preview_pairs() {
        let file = std::env::var("NS_ADAPTIVE_PAIRS").unwrap();
        let pairs: Vec<Value> = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
        assert!(!pairs.is_empty());
        for row in pairs {
            let (req, res, status) = (&row["request"], &row["response"], &row["status"]);
            assert!(matches(req, res, status));
            let mut wrong_mode=req.clone();
            wrong_mode["repair_kind"]=json!(if req["repair_kind"]=="strand" {"fine_light"} else {"strand"});
            assert!(!matches(&wrong_mode,res,status));
            if req["repair_kind"]=="sample" {
                let mut moved=req.clone();
                moved["sample_offset"]=json!([499,2]);
                assert!(!matches(&moved,res,status));
            }
            let mut wrong = req.clone();
            wrong["adaptive"] = json!(false);
            assert!(!matches(&wrong, res, status));
            let mut changed = res.clone();
            changed["result"]["diagnostics"]["adaptive"]["translated"] = json!(999);
            assert!(!matches(req, &changed, status));
        }
    }
    #[test]
    #[ignore = "requires NS_PATCH_PAIRS: isolated Python core request/response pairs"]
    fn actual_core_pairs_and_invalid_cases() {
        let file=std::env::var("NS_PATCH_PAIRS").unwrap();let data:Value=serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
        for name in ["defaults","explicit_integer","partial_and_null","float_fraction","automation_driver_shape","empty_mask_id","false_mask_id"] {
            let item=&data["cases"][name];let q=&item["request"];let result=item["response"].clone();
            let version=&result["version"];let report=&result["report"];let status=json!({"current_version":q["expected_version"],"versions":[{"id":q["expected_version"],"image":{"sha256":report["reference_sha256"]}},version]});
            let response=json!({"result":result});assert!(matches(q,&response,&status),"{name}");
            let mut wrong=response.clone();wrong["result"]["report"]["version_id"]=json!("wrong");assert!(!matches(q,&wrong,&status),"{name}");
            let mut wrong=response.clone();wrong["result"]["version"]["candidate_id"]=json!("wrong");assert!(!matches(q,&wrong,&status),"{name}");
            let mut wrong=response.clone();wrong["result"]["report"]["reference_sha256"]=json!("wrong");assert!(!matches(q,&wrong,&status),"{name}");
            let mut wrong=response.clone();wrong["result"]["version"]["parameters"]["opacity"]=json!(0.123);assert!(!matches(q,&wrong,&status),"{name}");
            let mut wrong=response.clone();wrong["result"].as_object_mut().unwrap().remove("mask_id");assert!(!matches(q,&wrong,&status),"{name}: missing result mask");
            let mut wrong=response.clone();wrong["result"]["version"]["parameters"].as_object_mut().unwrap().remove("mask_id");assert!(!matches(q,&wrong,&status),"{name}: missing version mask");
            let mut stale=status.clone();stale["current_version"]=json!("other");assert!(!matches(q,&response,&stale),"{name}");
        }
        for name in ["unknown","invalid_bool"] {assert!(normalized(&data["cases"][name]["request"]).is_none());}
    }
}

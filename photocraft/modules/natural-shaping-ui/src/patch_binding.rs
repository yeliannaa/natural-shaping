//! Request/response consistency for a single patch-preview operation.
use serde_json::{Value, json};

fn text<'a>(v: &'a Value, key: &str) -> &'a str { v.get(key).and_then(Value::as_str).unwrap_or("") }
fn number(v: Option<&Value>, default: f64, min: f64, max: f64) -> Option<f64> {
    let n = match v { None => default, Some(v) => v.as_f64()? };
    (n.is_finite() && n >= min && n <= max).then_some(n)
}
pub(crate) fn normalized(request: &Value) -> Option<Value> {
    if text(request, "op") != "patch_preview" || text(request,"project").is_empty() || text(request,"expected_version").is_empty() || text(request,"candidate_id").is_empty() { return None; }
    let mask = request.get("mask_id").unwrap_or(&Value::Null);
    let mut alignment = serde_json::Map::new(); let mut tone = serde_json::Map::new();
    let a=request.get("alignment").filter(|v|!v.is_null()); let t=request.get("tone").filter(|v|!v.is_null());
    if a.is_some_and(|v|v.as_object().is_none_or(|o|o.keys().any(|k|!matches!(k.as_str(),"dx"|"dy"|"scale")))) || t.is_some_and(|v|v.as_object().is_none_or(|o|o.keys().any(|k|!matches!(k.as_str(),"enabled"|"strength"|"max_shift")))) {return None;}
    for (key,default,min,max) in [("dx",0.,-4096.,4096.),("dy",0.,-4096.,4096.),("scale",1.,0.8,1.25)] {alignment.insert(key.into(),json!(number(a.and_then(|v|v.get(key)),default,min,max)?));}
    let enabled=match t.and_then(|v|v.get("enabled")) {None=>false,Some(v)=>v.as_bool()?};tone.insert("enabled".into(),json!(enabled));
    for (key,default,min,max) in [("strength",0.5,0.,1.),("max_shift",16.,0.,32.)] {tone.insert(key.into(),json!(number(t.and_then(|v|v.get(key)),default,min,max)?));}
    Some(json!({"alignment":alignment,"tone":tone,"mask_id":mask,"feather":number(request.get("feather"),0.,0.,256.)?,"opacity":number(request.get("opacity"),1.,0.,1.)?}))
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
    if n["tone"]["enabled"]!=p["tone"]["enabled"] {return false;}
    for key in ["strength","max_shift"] {if !number_equal(&n["tone"][key],&p["tone"][key]) {return false;}}
    true
}

#[cfg(test)]
mod tests {
    use super::*;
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

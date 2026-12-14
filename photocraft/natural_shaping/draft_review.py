"""Order the review of annotated areas without approving or altering any pixels."""
from .draft_routes import compare_draft, draft_routes, DETAIL
from .edge_registration import _vision


def review_order(source, candidate, regions, *, same_frame=True):
    """Derive review priority, not permissions or a pixel mask."""
    plan = draft_routes(source.size, regions, same_frame=same_frame)
    scan = compare_draft(source, candidate, plan)
    result = dict(draft=plan, status=scan["status"], queue=[], pixels_modified=False)
    if scan["status"] != "review":
        return result
    cv, np = _vision()
    from PIL import Image
    src = np.asarray(source.convert("L"), np.float32)
    dst = np.asarray(candidate.convert("L").resize(source.size, Image.Resampling.LANCZOS), np.float32)
    factor = max(candidate.width/source.width, candidate.height/source.height)
    queue = result["queue"]
    for i, entry in enumerate(scan["checks"]):
        x,y,w,h = entry["rect"]
        base = src[y:y+h, x:x+w]
        other = dst[y:y+h, x:x+w]
        loss = float(np.percentile(base,90)-np.percentile(other,90))
        reasons = []
        if entry["kind"] in DETAIL:
            reasons.append("verify_original_marks")
        if entry["route"] == "inspect":
            reasons.append("manual_scope")
        if entry["action"] == "inspect_low_detail":
            reasons.append("insufficient_detail")
        if entry.get("peak", 1.) < .40 or entry.get("peak") is None and "peak" in entry:
            reasons.append("weak_match")
        if max(map(abs, entry.get("offset", [0,0]))) > 3:
            reasons.append("position_change")
        if loss > 35:
            reasons.append("highlight_loss")
        if entry["route"] == "image":
            priority, instruction = "design", "review_full_frame"
        else:
            priority = "native_first" if reasons else "context"
            if entry["route"] == "backup":
                instruction = "compare_marks_only"
            elif entry["route"] == "inspect":
                instruction = "inspect_overlap_or_unknown"
            else:
                instruction = "follow_connected_contour"
        queue.append(dict(index=i, label=entry["label"], rect=entry["rect"],
                          route=entry["route"], priority=priority, reasons=reasons,
                          highlight_loss=round(loss,1), instruction=instruction,
                          source_enlargement=round(factor,3), peak=entry.get("peak"),
                          offset=entry.get("offset")))
    queue.sort(key=lambda v: ["design", "native_first", "context"].index(v["priority"]))
    return result

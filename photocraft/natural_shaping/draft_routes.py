"""Read-only routing of labelled draft regions. No editing or adoption."""
from math import isfinite
from .errors import WorkflowError

DESIGN = frozenset({"portrait", "lighting", "texture"})
GUARD = frozenset({"contact", "structure", "pose", "reflection"})
DETAIL = frozenset({"credit", "ink", "emblem"})


def _invalid(message):
    raise WorkflowError("invalid_argument", message)


def _size(pair):
    if not isinstance(pair, (tuple, list)) or len(pair) != 2 or any(
            type(a) is not int or not 0 < a <= 100000 for a in pair):
        _invalid("Expected a positive pixel size")
    return pair


def _overlap(a, b):
    x, y, w, h = a
    u, v, s, t = b
    return x < u+s and u < x+w and y < v+t and v < y+h


def draft_routes(size, regions, *, same_frame=True):
    """Group source-space [x,y,width,height,label,kind] entries by review need.

    Labels are supplied by the photographer, not inferred from the filename.
    A backup is only a source reference. It never grants permission to paste.
    """
    width, height = _size(size)
    if type(same_frame) is not bool or not isinstance(regions, list) or not 1 <= len(regions) <= 256:
        _invalid("Supply 1 to 256 labelled regions and a boolean same_frame")
    rows = []
    for raw in regions:
        if not isinstance(raw, (list, tuple)) or len(raw) != 6:
            _invalid("Expected a rectangle, label and kind")
        x, y, w, h, label, kind = raw
        if (any(type(z) is not int for z in raw[:4]) or x < 0 or y < 0 or
                w <= 0 or h <= 0 or x+w > width or y+h > height):
            _invalid("Draft rectangle outside source frame")
        if not isinstance(label, str) or not label.strip() or not isinstance(kind, str):
            _invalid("Specify a label and kind")
        route = ("image" if kind in DESIGN else "protect" if kind in GUARD
                 else "backup" if kind in DETAIL else "inspect")
        rows.append(dict(rect=[x,y,w,h], label=label, kind=kind, route=route))
    protected = [k for k, other in enumerate(rows) if other["route"] in ("protect", "inspect")]
    for i, row in enumerate(rows):
        flags = []
        if not same_frame:
            flags.append("mapping_required")
        if min(row["rect"][2:]) < 24:
            flags.append("small_detail")
        touches = [k for k in protected if k != i and _overlap(row["rect"], rows[k]["rect"])]
        if touches:
            flags.append("contact_overlap")
        if row["route"] == "backup" and flags:
            row["route"] = "inspect"
        row.update(flags=flags, overlaps=touches)
    return dict(size=[width,height], regions=rows, same_frame=same_frame, pixels_modified=False)


def compare_draft(source, candidate, plan):
    """Screen for changed structure using masked frame coordinates, not OCR.

    A difference queues visual inspection. A high score never approves a photo.
    """
    from .edge_registration import _vision
    from PIL import Image
    cv, np = _vision()
    w,h = _size(source.size)
    if not isinstance(plan,dict) or list(source.size) != plan.get("size"):
        _invalid("Draft/source size mismatch")
    if w*h > 24000000 or candidate.width*candidate.height > 24000000:
        _invalid("Use a smaller proof for draft comparison")
    if not plan.get("same_frame") or abs(w*candidate.height/(h*candidate.width)-1) > .012:
        return dict(status="mapping_required", checks=[], pixels_modified=False)
    # Reconstruct routes to prevent a stale client declaration from overriding a guard.
    entries = plan.get("regions")
    if not isinstance(entries, list) or any(not isinstance(r,dict) or not isinstance(r.get("rect"),list) for r in entries):
        _invalid("Invalid region list")
    rows = draft_routes((w,h),[[*r["rect"], r.get("label"), r.get("kind")] for r in entries])["regions"]
    base = np.asarray(source.convert("L"),np.float32)
    other = np.asarray(candidate.convert("L").resize((w,h),Image.Resampling.LANCZOS),np.float32)
    def detail(a):
        return a-cv.GaussianBlur(a,(0,0),1.75)
    a,b = detail(base),detail(other)
    checks = []
    for r in rows:
        if r["route"] == "image":
            checks.append(dict(r, action="visual_design"))
            continue
        x,y,u,v = r["rect"]
        block=a[y:y+v,x:x+u]
        strength=float(block.std())
        if min(u,v)<8 or strength<2.0:
            checks.append(dict(r, action="inspect_low_detail"))
            continue
        pad=min(8,max(2,min(u,v)//6))
        left,top=max(0,x-pad),max(0,y-pad)
        search=b[top:min(h,y+v+pad),left:min(w,x+u+pad)]
        matches=cv.matchTemplate(search,block,cv.TM_CCOEFF_NORMED)
        _,peak,_,(ix,iy)=cv.minMaxLoc(matches)
        dx,dy=ix+left-x,iy+top-y
        stable=isfinite(peak) and peak>=.65 and max(abs(dx),abs(dy))<=3
        checks.append(dict(r, action="routine_review" if stable else "priority_review",
                           peak=round(peak,4) if isfinite(peak) else None, offset=[dx,dy]))
    return dict(status="review",checks=checks,pixels_modified=False)

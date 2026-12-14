"""Diagnostic sampling of the solved Wendland field, not another geometry pass."""
import math


def _stretch(x, y, terms):
    # Differentiate phi(r) = (1-r)^4 (4r+1), including the identity map.
    a, b, c, d = 1., 0., 0., 1.
    for (sx, sy), radius, (u, v) in terms:
        dx, dy = x-sx, y-sy
        r = math.hypot(dx, dy)/radius
        if r >= 1:
            continue
        slope = -20*(1-r)**3/(radius*radius)
        a += slope*dx*u
        b += slope*dy*u
        c += slope*dx*v
        d += slope*dy*v
    plus, minus = math.hypot(a+d, b-c), math.hypot(a-d, b+c)
    return (plus-minus)/2, (plus+minus)/2, a*d-b*c


def _lip_metrics(rect, terms):
    # Measure the solved field, including contributions from nearby groups.
    # The rectangle is operator-selected. Its centreline is not a lip detector.
    x, y, w, h = rect
    def mapped(u, v):
        px, py = u, v
        for (sx, sy), radius, (dx, dy) in terms:
            t = math.hypot(u-sx, v-sy)/radius
            if t < 1:
                weight = (1-t)**4 * (4*t+1)
                px += dx*weight
                py += dy*weight
        return px, py
    ratios, row = [], []
    for k in range(17):
        u = x + w*(.05+.9*k/16)
        a, b = mapped(u, y+h*.25), mapped(u, y+h*.75)
        ratios.append(math.dist(a, b)/(h*.5))
        row.append(mapped(u, y+h*.5))
    return {"rect": rect, "vertical_span_min": round(min(ratios), 4),
            "vertical_span_max": round(max(ratios), 4),
            "width_ratio": round(math.dist(row[0], row[-1])/(w*.9), 4),
            "edge_height_change_px": round(row[-1][1]-row[0][1], 3),
            "center_lift_px": round((row[0][1]+row[-1][1])*.5-row[8][1], 3)}


def review_field(operation):
    """Find candidate inspection points. This is not the continuous no-fold bound."""
    terms = [(drag["source"], drag["radius"], coeff) for drag, coeff in
             zip(operation["drags"], operation["coefficients"])]
    regions = operation["control_regions"]
    smallest = largest = 1.
    count = 0
    worst = None
    peak = 0.
    for (x, y), radius, _ in terms:
        for i in range(-5, 6):
            for j in range(-5, 6):
                if i*i+j*j >= 36:
                    continue
                px, py = x+radius*i/6, y+radius*j/6
                if not any(rx <= px < rx+w and ry <= py < ry+h
                           for rx, ry, w, h in (r["rect"] for r in regions)):
                    continue
                low, high, area = _stretch(px, py, terms)
                smallest = min(smallest, low)
                largest = max(largest, high)
                count += 1
                severity = max(1-low, high-1)
                if severity > peak:
                    peak = severity
                    worst = {"point": [round(px, 2), round(py, 2)], "area_ratio": round(area, 4)}
    warnings, lips = [], []
    if peak > .15:
        warnings.append(f"请放大检查 {worst['point']} 附近，采样到的局部伸缩偏离原比例超过 15%。")
    for group in operation["linked_groups"]:
        if group["kind"] != "expression":
            continue
        for area in group["control_regions"]:
            if area["role"] != "lip_seam":
                continue
            row = _lip_metrics(area["rect"], terms)
            lips.append({"group": group["id"], **row})
            if (row["vertical_span_min"] < .88 or row["vertical_span_max"] > 1.12
                    or abs(row["width_ratio"]-1) > .12
                    or abs(row["edge_height_change_px"]) > max(1, area["rect"][3]*.16)):
                warnings.append("唇区局部厚度、宽度或两端高差变化较大，请在原尺寸核对嘴角和唇线。")
        roles = set()
        for drag in group["drags"]:
            x, y = drag["source"]
            if (x, y) == tuple(drag["target"]) or not group["strength"]:
                continue
            for area in group["control_regions"]:
                rx, ry, w, h = area["rect"]
                if rx <= x < rx+w and ry <= y < ry+h:
                    roles.add(area["role"])
        if "lip_seam" in roles and not roles.intersection({"eyelid", "cheek"}):
            warnings.append("表情只移动了唇区控制点。请核对嘴角、唇缝与眼颊神情，再决定是否采用。")
    return {"sample_count": count, "min_stretch": round(smallest, 5), "max_stretch": round(largest, 5),
            "worst_sample": worst, "lip_regions": lips, "warnings": warnings, "advisory_only": True}

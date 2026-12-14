"""Read-only checks of independently specified native landmarks and paths."""
from .errors import WorkflowError

NOTES = {
    'target_missed': '有必修点未选中，请核对位置和遮挡。',
    'band_uncovered': '亮带路径未选全，请检查两端和中间。',
    'loop_uncovered': '轮廓有未覆盖段，请检查闭合边。',
    'protected_target': '目标碰到保护区，请核对目标。保留保护区。',
    'target_residual': '选中位置的细节与同位参考仍有差异。',
    'band_break': '亮带局部恢复不足，请检查亮度跳变。',
    'loop_break': '轮廓仍有断点，请沿完整一圈复核。',
    'unmeasured': '缺少有效的同位参考或存在透明像素，需人工核实。',
}


def invalid(message):
    raise WorkflowError("invalid_argument", message)


def samples(tracks, size):
    """Rasterize open and cyclic polylines including their final segment."""
    if not isinstance(tracks, list) or not 1 <= len(tracks) <= 24:
        invalid("Supply 1 to 24 review tracks.")
    budget = 16384
    for row in tracks:
        if not isinstance(row, dict) or set(row) != {"kind", "points"}:
            invalid("A track needs only kind and points.")
        kind, pts = row["kind"], row["points"]
        if kind not in ("points", "band", "loop") or not isinstance(pts, list) or not 1 <= len(pts) <= 256:
            invalid("Use points, band or loop and up to 256 native coordinate pairs.")
        for p in pts:
            if not isinstance(p, list) or len(p) != 2 or any(
                    type(c) is not int or not 0 <= c < limit for c, limit in zip(p, size)):
                invalid("Review points must be integer pairs inside the native image.")
        if kind == "loop" and pts[0] == pts[-1]:
            pts = pts[:-1]
        if len(set(map(tuple, pts))) < {"points": 1, "band": 2, "loop": 3}[kind]:
            invalid("Insufficient distinct points.")
        if kind == "loop" and not sum(x*v-y*u for (x,y),(u,v) in zip(pts, pts[1:]+pts[:1])):
            invalid("A loop must enclose an area.")
        if kind == "points":
            path = pts[:]
        else:
            path = []
            ends = pts[1:] + (pts[:1] if kind == "loop" else [])
            for (x,y),(u,v) in zip(pts, ends):
                n = max(abs(u-x), abs(v-y))
                if n + len(path) > budget:
                    invalid("Split long review paths into smaller tasks.")
                path.extend([round(x + (u-x)*i/n), round(y + (v-y)*i/n)] for i in range(n))
            if kind == "band":
                path.append(pts[-1])
        budget -= len(path)
        if budget < 0:
            invalid("Review paths exceed the sample limit.")
        yield kind, path


def _runs(flags, closed):
    spans = []
    for i, yes in enumerate(flags):
        if yes:
            if spans and spans[-1][-1]+1 == i:
                spans[-1].append(i)
            else:
                spans.append([i])
    if closed and len(spans)>1 and flags[0] and flags[-1]:
        spans[0] = spans.pop() + spans[0]
    return spans


def _residual(x, y, base, output, ref, origin):
    # Only for explicitly registered restoration. Compare a small neighbourhood
    # to tolerate subpixel rounding of a hand-drawn centreline.
    left, top = origin
    before = after = count = 0
    for j in range(max(y-1,0), min(y+2,base.height)):
        for i in range(max(x-1,0), min(x+2,base.width)):
            if not (0 <= i-left < ref.width and 0 <= j-top < ref.height):
                return None
            r = ref.getpixel((i-left,j-top))
            a, b = base.getpixel((i,j)), output.getpixel((i,j))
            if min(r[3],a[3],b[3]) < 255:
                return None
            old = max(abs(a[c]-r[c]) for c in range(3))
            new = max(abs(b[c]-r[c]) for c in range(3))
            if max(old,new) >= 12:
                count += 1
                before += old
                after += new
    return before, after, count


def evaluate(tracks, mask, protected=None, *, base=None, output=None,
             reference=None, origin=(0,0)):
    rows = []
    for kind, path in samples(tracks, mask.size):
        misses, blocked, residual, unknown, measurements = [], [], [], [], []
        for x,y in path:
            hard = protected is not None and protected.getpixel((x,y)) != 0
            absent = mask.getpixel((x,y)) == 0
            misses.append(absent and not hard)
            blocked.append(hard)
            check = (0,0,0)
            if reference is not None and not hard and not absent:
                check = _residual(x, y, base, output, reference, origin)
            measurements.append(check or (0,0,0))
            pre, post, count = measurements[-1]
            residual.append(count >= 2 and post >= max(12*count, .35*pre))
            unknown.append(check is None)
        # A long, weak strip can be visible even without isolated high peaks.
        # Do not bridge masked, protected or unmeasurable stretches.
        if kind == "band" and reference is not None:
            for i in range(len(path)-9):
                segment = measurements[i:i+10]
                if all(r[2] >= 2 for r in segment):
                    pre, post, count = map(sum, zip(*segment))
                    if post >= max(8*count, .24*pre):
                        residual[i:i+10] = [True]*10
        warnings = []

        def warn(flags, code, min_length=1):
            spans = [s for s in _runs(flags, kind == "loop") if len(s) >= min_length]
            if not spans:
                return
            first = max(spans, key=len)
            pos = path[first[len(first)//2]]
            warnings.append(dict(code=code, note=NOTES[code]+f" ({pos[0]}, {pos[1]})",
                                 at=pos, count=sum(map(len, spans)), longest=len(first),
                                 start=path[first[0]], end=path[first[-1]]))
        warn(blocked, "protected_target")
        warn(misses, {"points":"target_missed","band":"band_uncovered","loop":"loop_uncovered"}[kind])
        warn(unknown, "unmeasured")
        warn(residual, {"points":"target_residual","band":"band_break","loop":"loop_break"}[kind],
             1 if kind=="points" else 3)
        rows.append(dict(kind=kind, samples=len(path), missing=sum(misses),
                         protected=sum(blocked), warnings=warnings))
    codes = sorted({z['code'] for row in rows for z in row['warnings']})
    status = "incomplete" if "unmeasured" in codes else "inspect" if codes else "no_flag"
    return dict(tracks=rows, compared_reference=reference is not None,
                screening=dict(status=status, codes=codes), review_required=True, staged=False)


def registered_crop(probe, report, base, output, reference, origin, effective, opacity):
    """Refine relative change warnings only inside a complete registered preview."""
    if (not report['compared_reference'] or report['screening']['status'] != 'no_flag'
            or not probe['all_in_crop'] or probe['screening']['status'] == 'incomplete'):
        return
    x, y, w, h = probe['crop']
    box = (x, y, x+w, y+h)
    u, v = x-origin[0], y-origin[1]
    if min(u, v) < 0 or u+w > reference.width or v+h > reference.height:
        return
    target = reference.crop((u, v, u+w, v+h)).convert('RGBA')
    actual = output.crop(box).convert('RGBA')
    if any(im.getchannel('A').getextrema()[0] < 255 for im in (target, actual)):
        return
    if actual.tobytes() == target.tobytes():
        # Unchanged correct details and restored texture can trigger these
        # heuristics. Preserve their original evidence for audit.
        for area in probe['areas']:
            notes = area['warnings']
            quiet = [z for z in notes if z['code'] in ('weak', 'weave_changed')]
            if quiet:
                area['resolved_by_exact_reference'] = quiet
                area['warnings'] = [z for z in notes if z not in quiet]
        codes = sorted({z['code'] for area in probe['areas'] for z in area['warnings']})
        probe['screening'].update(codes=codes, status='inspect' if codes else 'no_flag')
        report['crop_exact'] = True
        return
    if opacity != 1:
        return
    # A centreline can be intact while the dim edge of a highlight still
    # contains a narrow seam. Require a connected run inside the tapered mask.
    from .adaptive_patch import _vision
    cv, np = _vision()
    mask = np.asarray(effective.crop(box))
    ref = np.asarray(target, dtype=np.int16)[:, :, :3]
    def distance(image):
        return np.abs(np.asarray(image, dtype=np.int16)[:, :, :3]-ref).max(axis=2)
    before, after = distance(base.crop(box)), distance(actual)
    edge = (mask > 0) & (mask < 255) & (before >= 16) & (after >= 16) & (after >= .3*before)
    if not edge.any():
        return
    count, labels, stats, _ = cv.connectedComponentsWithStats(edge.astype(np.uint8), connectivity=8)
    for i in range(1, count):
        if stats[i, cv.CC_STAT_AREA] < 6:
            continue
        yy, xx = np.where(labels == i)
        peak = int(np.argmax(after[yy, xx]))
        X, Y = int(xx[peak])+x, int(yy[peak])+y
        for area in probe['areas']:
            l, t, a, b = area['rect']
            if l <= X < l+a and t <= Y < t+b:
                area['warnings'].append(dict(code='edge_residual', at=[X,Y],
                    note=f'边缘仍与同位参考有连续差异，请核对羽化与保护范围 ({X}, {Y})。'))
                screen = probe['screening']
                screen.update(status='inspect', codes=sorted(set(screen['codes']) | {'edge_residual'}))
                return


def attach(probe, report, tracks, registered):
    probe.update(structure=report, review_tracks=tracks, registered_review=registered)
    screen = probe['screening']
    screen['codes'] = sorted(set(screen['codes']) | set(report['screening']['codes']))
    if report['screening']['status']=='incomplete':
        screen['status']='incomplete'
    elif screen['codes'] and screen['status']=='no_flag':
        screen['status']='inspect'

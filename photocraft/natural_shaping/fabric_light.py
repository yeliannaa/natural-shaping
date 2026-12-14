"""Wide registration only for corroborated weave, plus a low-band light fallback."""


def weave_offset(ref, donor, selected, rect, cv, np):
    """Return an integer donor offset only when multiple subregions agree."""
    x, y, w, h = rect
    if min(w, h) < 16 or w*h > 180000:
        return (0, 0), {"reason": "outside_search_size"}
    valid = cv.erode(selected.astype(np.uint8), np.ones((5, 5), np.uint8),
                     borderType=cv.BORDER_CONSTANT, borderValue=0)
    if valid.sum() < 96:
        return (0, 0), {"reason": "small_area"}
    radius = min(24, max(8, min(w, h)//2))
    x0, y0 = max(0, x-radius), max(0, y-radius)
    x1, y1 = min(donor.width, x+w+radius), min(donor.height, y+h+radius)
    search = donor.crop((x0, y0, x1, y1))
    if search.getchannel("A").getextrema()[0] != 255:
        return (0, 0), {"reason": "alpha_gap"}

    def detail(image):
        gray = np.asarray(image.convert("RGB"), np.float32).mean(axis=2)
        return gray - cv.GaussianBlur(gray, (5, 5), 1.)

    a, b = detail(ref), detail(search)
    if np.abs(a[valid != 0]).mean() < .6:
        return (0, 0), {"reason": "flat"}
    scores = cv.matchTemplate(b, a, cv.TM_CCORR_NORMED, mask=valid)
    scores[~np.isfinite(scores)] = -1.
    py, px = np.unravel_index(scores.argmax(), scores.shape)
    dx, dy = int(px+x0-x), int(py+y0-y)
    initial = float(scores[y-y0,x-x0])
    best = float(scores[py,px])
    scores[max(0,py-1):py+2,max(0,px-1):px+2] = -1.
    margin = best - float(scores.max())
    info = dict(reason="unchanged_or_uncertain", peak=round(best,4),
                initial=round(initial,4), margin=round(margin,4))
    if (best < .85 or best-initial < .10 or margin < .10 or
            max(abs(dx),abs(dy)) >= radius or px in (0,scores.shape[1]-1)
            or py in (0,scores.shape[0]-1)):
        return (0, 0), info
    # The strongest highlight alone cannot authorise moving the other folds.
    target = b[py:py+h,px:px+w]
    ys,xs = np.nonzero(valid)
    axis = xs if w >= h else ys
    half = axis < np.median(axis)
    support = []
    for side in (half, ~half):
        u, v = a[ys[side], xs[side]], target[ys[side], xs[side]]
        support.append(float(u@v)/max(1.,float(np.linalg.norm(u)*np.linalg.norm(v))))
    info["half_support"] = [round(s,4) for s in support]
    if min(support) < .75:
        return (0, 0), info
    return (dx, dy), dict(info,reason="matched")


def broad_lift(master, field, weight, np):
    """Use only the broad field when the fine structures disagree."""
    # Discount the common exposure bias, preserve coherent illumination and
    # roll off the gain on near-black surfaces and clipped coloured highlights.
    floor = np.clip(np.percentile(field[weight > 0], 15), 0., 16.)
    level = np.maximum(0., field-.65*floor)
    lift = 44. * np.tanh(level / 72.)
    shadows = np.clip(master.mean(axis=2)/36., .18, 1.)
    headroom = 255. - master.max(axis=2)
    return master + np.minimum(lift*shadows, headroom)[...,None]

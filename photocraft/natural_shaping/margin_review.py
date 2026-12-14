"""Draft-only hints for a selection ending just inside a long contrast edge."""
from PIL import Image, ImageChops, ImageDraw

from .edge_registration import _vision
from .errors import WorkflowError


def _edge(gray, start, end, sign, np, cv):
    delta = end-start
    length = float(np.linalg.norm(delta))
    if length < 120:
        return
    normal = np.array([delta[1], -delta[0]]) * sign / length
    # Examine 64 strips perpendicular to the polygon. Vote for one nearby
    # straight line, allowing perspective divergence between the two ends.
    t = np.linspace(.035,.965,64)
    samples = start + t[:,None]*delta
    ext = min(48, int(length*.14))
    distances = np.arange(-12,ext+7)
    xy = samples[:,None,:]+distances[None,:,None]*normal
    values = cv.remap(gray, xy.astype(np.float32), None, cv.INTER_LINEAR,
                      borderMode=cv.BORDER_REPLICATE).astype(np.float32)
    change = values[:,6:]-values[:,:-6]
    left,right = np.mgrid[-8:ext+1:2,-8:ext+1:2]
    offsets = left[...,None]*(1.-t) + right[...,None]*t
    contrast = change[np.arange(len(t)), np.rint(offsets).astype(np.int32)+9]
    vote = np.clip(contrast, -96.,96.)
    strength = np.abs(vote.mean(axis=-1))
    score = strength - .15*np.abs(left-right)
    i,j = np.unravel_index(score.argmax(), score.shape)
    a,b = int(left[i,j]),int(right[i,j])
    signal = contrast[i,j]
    polarity = np.sign(np.mean(vote[i,j]))
    support = float((polarity*signal >= 28).mean())
    if support < .62 or strength[i,j] < 40 or max(a,b) < 7 or (a+b) < 4:
        return
    # Extend slightly beyond the proposed material edge for inward feather.
    h,w = gray.shape
    points = [start-normal*2, end-normal*2, end+normal*max(1,b+7), start+normal*max(1,a+7)]
    points = np.rint(np.clip(points, (0,0), (w-1,h-1))).astype(int).tolist()
    # An edge continuing out of frame must not leave a sliver at the border.
    for anchor, pair in ((start, (0,3)), (end, (1,2))):
        for axis, limit in enumerate((w-1,h-1)):
            if anchor[axis] in (0,limit) and abs(normal[axis]) < .45:
                for index in pair:
                    points[index][axis] = int(anchor[axis])
    if len({tuple(point) for point in points}) != 4:
        return
    return dict(region=dict(mode="target",shape="polygon",points=points),
                gap_pixels=[a,b],support=round(support,3),contrast=round(float(strength[i,j]),2))


def margin_hints(base, regions, target, protection):
    """Suggest additional draft polygons only. Do not mutate masks or render patches."""
    cv, np = _vision()
    if base.width*base.height > 24000000:
        raise WorkflowError("invalid_argument","Use a smaller canvas for draft edge checks.")
    gray = np.asarray(base.convert("L"))
    hints = []
    checked = 0
    for index, region in enumerate(regions):
        if region["mode"] != "target" or region["shape"] != "polygon":
            continue
        pts = np.asarray(region["points"], np.float32)
        orientation = cv.contourArea(pts, oriented=True)
        if abs(orientation) < 10000 or min(np.ptp(pts, axis=0)) < 64:
            continue
        for n,(a,b) in enumerate(zip(pts,np.roll(pts,-1,axis=0))):
            if np.linalg.norm(b-a)<120:
                continue
            if checked==128 or len(hints)==8:
                return hints
            checked+=1
            item = _edge(gray, a, b, np.sign(orientation), np, cv)
            if not item:
                continue
            points = item["region"]["points"]
            x,y=np.min(points,axis=0).tolist()
            x1,y1=(np.max(points,axis=0)+1).tolist()
            box = (x,y,x1,y1)
            add = Image.new("L",(x1-x,y1-y))
            ImageDraw.Draw(add).polygon([(u-x,v-y) for u,v in points],fill=255)
            extra = ImageChops.subtract(add,target.crop(box))
            if not extra.getbbox() or ImageChops.multiply(add,protection.crop(box)).getbbox():
                continue
            count = extra.histogram()[255]
            if count < 40 or count > abs(orientation)*.24:
                continue
            hints.append(dict(item, region_index=index, side_index=n, extra_pixels=count))
    return hints

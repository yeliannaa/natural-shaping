"""Read-only, native-coordinate selection suggestions from independent guides."""
from PIL import Image, ImageChops
from .errors import WorkflowError
from .structure_review import samples, evaluate


def _follow(gray, pts, kind, radius, protected):
    """Trace near each chord. Pin vertices and limit deviations in gaps."""
    from .adaptive_patch import _vision
    cv, np = _vision()
    band = kind == 'band'
    steps = max(1, min(6, int(radius*.45)))
    offsets = np.arange(-steps, steps+1)
    coords = list(pts)
    if not band and coords[-1] != coords[0]:
        coords.append(coords[0])
    route, reliable = [coords[0]], []
    # Unit change in lateral position at most once per sample.
    jump = np.abs(offsets[:,None] - offsets[None,:])
    penalty = np.where(jump <= 1, jump*7., 1e7)
    for p, q in zip(coords, coords[1:]):
        dx, dy = q[0]-p[0], q[1]-p[1]
        n = max(abs(dx), abs(dy))
        if n < 4:
            if p != q:
                route.append(q)
            continue
        norm = (dx*dx + dy*dy)**.5
        nx, ny = -dy/norm, dx/norm
        along = np.arange(n+1)[:,None]/n
        xx = p[0] + dx*along + nx*offsets
        yy = p[1] + dy*along + ny*offsets
        def lookup(x, y):
            return cv.remap(gray, x.astype('float32'), y.astype('float32'),
                            cv.INTER_LINEAR, borderMode=cv.BORDER_REPLICATE)
        span = max(2, min(6, radius*.5)) if band else 1.5
        left, right = lookup(xx-nx*span,yy-ny*span), lookup(xx+nx*span,yy+ny*span)
        strength = lookup(xx,yy)-(left+right)*.5 if band else np.abs(left-right)
        valid = (xx>=0)&(yy>=0)&(xx<gray.shape[1])&(yy<gray.shape[0])
        strength[~valid] = 0
        reliable.extend(strength.max(axis=1) >= 12)
        cost = 3.*np.abs(offsets)+.45*offsets**2 - np.clip(strength-9,0,55)
        score = np.full(len(offsets), 1e9)
        score[steps] = 0
        back = []
        for row in cost[1:]:
            choices = score[:,None]+penalty
            back.append(choices.argmin(axis=0))
            score = choices.min(axis=0)+row
        j, part = steps, []
        for i in range(n,0,-1):
            part.append([round(float(xx[i,j])), round(float(yy[i,j]))])
            j = back[i-1][j]
        route.extend(reversed(part))
    visible = sum(map(int,reliable))/max(1,len(reliable))
    if visible < .35:
        return coords, 'weak_signal'
    if any(not (0<=x<gray.shape[1] and 0<=y<gray.shape[0])
           or protected.getpixel((x,y)) for x,y in route):
        return coords, 'check_bounds'
    reduced = cv.approxPolyDP(np.asarray(route,np.int32), .72, not band).reshape(-1,2).tolist()
    if not band and reduced and reduced[0] != reduced[-1]:
        reduced.append(reduced[0])
    if len(reduced) < (2 if band else 4):
        return coords, 'short_path'
    return reduced, 'traced'


def propose(image, tracks, radius, hard, regions, strokes):
    from .quality import _paint
    if type(radius) not in (int,float) or not 1 <= radius <= 96:
        raise WorkflowError('invalid_argument', 'Choose a guide radius from 1 to 96 native pixels.')
    paths = list(samples(tracks,image.size))
    if any(len(path)>9600 for _,path in paths):
        raise WorkflowError('invalid_argument','Split long paths before drafting.')
    if not isinstance(regions,list) or not isinstance(strokes,list):
        raise WorkflowError('invalid_region','Supply a list of regions and strokes.')
    if any(not isinstance(r,dict) or r.get('mode')!='protect' for r in regions+strokes):
        raise WorkflowError('invalid_region','Only protection marks may be inherited.')
    empty = Image.new('L',image.size)
    _, manual = _paint(image.size,empty,strokes,regions)
    guarded = ImageChops.lighter(manual,hard)
    out, states = [], []
    gray = None
    def stroke(points):
        out.append(dict(mode='target',radius=radius,points=points))
    for track in tracks:
        pts, kind = track['points'], track['kind']
        if kind=='points':
            for p in pts:
                stroke([p])
            states.append('pins')
            continue
        if gray is None:
            import numpy as np
            gray = np.asarray(image.convert('L'),np.float32)
        route, status = _follow(gray,pts,kind,radius,guarded)
        stroke(route)
        states.append(status)
    if len(out)+len(regions)+len(strokes)>2048:
        raise WorkflowError('invalid_region','Split the drawing into smaller selections.')
    raw,_ = _paint(image.size,empty,out,[])
    allowed = ImageChops.subtract(raw,guarded)
    overlap = ImageChops.darker(raw,guarded).getbbox() is not None
    hints = evaluate(tracks,allowed,guarded)
    # This routing hint never bypasses the final patch probe or the user's review.
    simple = len(out)==1 and len(out[0]['points'])==1 and radius<=8 and not overlap
    return dict(add_strokes=out, trace=states, review_tracks=tracks, radius=radius,
                intersects_protection=overlap, coverage=hints, bounds=allowed.getbbox(),
                route='quick' if simple else 'preflight', staged=False, review_required=True)

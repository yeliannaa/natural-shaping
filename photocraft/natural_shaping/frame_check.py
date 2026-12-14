"""Original-frame preflight on oriented files. Never crop, rescale or write a master."""
from .errors import WorkflowError
from .images import load_image


def _content_geometry(source, target, before, after, cv, np):
    """Describe distributed texture, in pixels, independently of frame shape.

    The normalized similarity fit below cannot distinguish squeezing the
    content from extending an edge. Fit axes independently to the same
    bidirectional matches. Extrapolated edge positions are for review only.
    """
    fit, mask = cv.estimateAffine2D(source, target, ransacReprojThreshold=.008)
    if fit is None or mask is None or not np.isfinite(fit).all():
        return None
    keep = mask.ravel().astype(bool)
    xy = source[keep]
    # A long diagonal or one highly textured patch is not a frame reference.
    if (len(xy) < 14 or keep.mean() < .50 or np.ptp(xy, axis=0).min() < .32
            or cv.contourArea(cv.convexHull(xy.astype(np.float32))) < .08):
        return None
    # Matches use x / width, y / height on each canvas. Undo *both*
    # normalizations before comparing lengths, including on rotated edits.
    axes = fit[:, :2] * np.asarray(after)[:, None] / np.asarray(before)
    sx, sy = np.linalg.norm(axes, axis=0)
    if np.linalg.det(axes) <= 0 or min(sx, sy) < 1e-8:
        return None
    distance = (xy @ fit[:, :2].T + fit[:, 2] - target[keep]) * after
    mids = np.array([[0., .5], [.5, 0.], [1., .5], [.5, 1.]])
    mapped = mids @ fit[:, :2].T + fit[:, 2]
    margins = np.array([mapped[0, 0], mapped[1, 1], 1-mapped[2, 0], 1-mapped[3, 1]])
    return dict(inliers=len(xy), xy_scale=[round(float(v), 6) for v in (sx, sy)],
                x_vs_y=round(float(sx / sy), 6),
                margins_ltrb_px=[round(float(x), 1) for x in margins * np.tile(after, 2)],
                median_residual_px=round(float(np.median(np.linalg.norm(distance, axis=1))), 3))


def _match(first, second):
    from .adaptive_patch import _vision
    cv, np = _vision()
    det = cv.ORB_create(nfeatures=2400)
    def extract(im):
        gray = im.convert("L")
        gray.thumbnail((1100,1100))
        kp, des = det.detectAndCompute(np.asarray(gray), None)
        pts = np.array([k.pt for k in kp], np.float32).reshape(-1,2)
        return pts / np.array(gray.size, np.float32), des
    a, da = extract(first)
    b, db = extract(second)
    if min(len(a),len(b)) < 20:
        return None
    matcher = cv.BFMatcher(cv.NORM_HAMMING)
    def good(x,y):
        return {(m.queryIdx,m.trainIdx) for m,n in matcher.knnMatch(x,y,k=2)
                if m.distance < .78*n.distance}
    matches = sorted(good(da,db) & {(j,i) for i,j in good(db,da)})
    if len(matches) < 16:
        return None
    left, right = np.array(matches).T
    M, sel = cv.estimateAffinePartial2D(a[left],b[right], ransacReprojThreshold=.012)
    if M is None or not np.isfinite(M).all():
        return None
    keep = sel.ravel().astype(bool)
    xy = a[left[keep]]
    if len(xy)<14 or keep.mean()<.50 or np.ptp(xy,axis=0).min()<.32:
        return None
    corners = np.array([[0.,0.],[1.,0.],[0.,1.],[1.,1.]])
    delta = corners @ M[:,:2].T + M[:,2] - corners
    content = _content_geometry(a[left], b[right], first.size, second.size, cv, np)
    return dict(inliers=len(xy), matches=len(matches), content=content,
                corner_shift=round(float(abs(delta).max()),5),
                scale=round(float(np.linalg.norm(M[:,0])),5))


def quality_frame_check(source, candidate, check_geometry=True):
    """Advisory check for a same-frame edit. Use the planned frame as source."""
    if type(check_geometry) is not bool or not all(isinstance(x,str) and x.strip() for x in (source,candidate)):
        raise WorkflowError("invalid_argument", "Supply source and candidate file paths.")
    a, b = load_image(source), load_image(candidate)
    w,h = a.size
    u,v = b.size
    delta = u*h/(w*v)-1
    # Accept one pixel of rounding per dimension or a small resampling tolerance.
    codes = ["frame_ratio"] if abs(delta)>max(.003, 1/u+1/v) else []
    geometry = _match(a,b) if check_geometry else None
    if check_geometry:
        if not geometry:
            codes.append("geometry_unmeasured")
        elif geometry["corner_shift"]>.025:
            codes.append("frame_drift")
    status = ("inspect" if any(c.startswith("frame_") for c in codes)
              else "incomplete" if codes else "no_flag")
    return dict(source_size=list(a.size), candidate_size=list(b.size),
                ratio_error=round(delta,6), geometry=geometry, geometry_requested=check_geometry,
                screening=dict(status=status,codes=codes), review_required=True, staged=False)

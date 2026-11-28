"""Independent conservative certificate for a fixed analytic linked warp field.

Used as a fallback when the existing linked-field coarse bound exceeds its
limit. The source identity is supplied by the caller; verification against the
immutable project record remains the caller's duty. The certificate covers
only the fixed analytic field, not masks, inverse iteration, meshes, floating
renderer behaviour or aesthetic acceptance.
"""

from decimal import Decimal, localcontext, ROUND_CEILING, ROUND_FLOOR
import hashlib
import heapq
import json
import math
import re

from .errors import WorkflowError

_PRECISION = 80
_THRESHOLD = Decimal("0.35")
_ROUNDING_MARGIN = Decimal("0.000000001")
# Leave a conservative margin at the analytic decision boundary. This is not
# an error bound for the separate binary64 renderer or inverse mesh.
# The literal avoids ambient-context arithmetic on import.
_CERTIFICATION_THRESHOLD = Decimal("0.349999999")
_PEAK = Decimal("2.109375")
_QUARTER = Decimal("0.25")
_MAX_CONTROLS = 24
_MAX_CHILDREN = 16384


def _invalid(message):
    raise WorkflowError("invalid_argument", message)


def _float(value, label):
    if isinstance(value, bool) or not isinstance(value, (int, float)):
        _invalid(label + " must be a finite number.")
    try:
        result = float(value)
    except (OverflowError, ValueError):
        _invalid(label + " must be representable as a finite binary64 number.")
    if not math.isfinite(result):
        _invalid(label + " must be a finite number.")
    return result


def _inputs(drags, coefficients, source_version, source_sha256, max_children):
    if (not isinstance(drags, (list, tuple)) or not isinstance(coefficients, (list, tuple))
            or len(drags) != len(coefficients) or len(drags) > _MAX_CONTROLS):
        _invalid("Supply equally sized control and coefficient lists with at most 24 entries.")
    if not isinstance(source_version, str) or not source_version.strip():
        _invalid("An immutable source version is required.")
    if not isinstance(source_sha256, str) or not re.fullmatch(r"[0-9a-f]{64}", source_sha256):
        _invalid("An immutable lowercase source SHA-256 is required.")
    if isinstance(max_children, bool) or not isinstance(max_children, int) or not 0 <= max_children <= _MAX_CHILDREN:
        _invalid("The subdivision budget must be an integer from 0 to 16384.")
    controls = []
    for drag, coefficient in zip(drags, coefficients):
        if not isinstance(drag, dict) or not isinstance(drag.get("source"), (list, tuple)) or len(drag["source"]) != 2:
            _invalid("Each control must have a source point and positive radius.")
        if not isinstance(coefficient, (list, tuple)) or len(coefficient) != 2:
            _invalid("Each control requires exactly two coefficients.")
        x, y = (_float(value, "source coordinate") for value in drag["source"])
        radius = _float(drag.get("radius"), "radius")
        if radius <= 0:
            _invalid("Each control radius must be positive.")
        cx, cy = (_float(value, "coefficient") for value in coefficient)
        controls.append((x, y, radius, cx, cy))
    return controls


def _field_hash(controls, source_version, source_sha256):
    data = {"source_version": source_version, "source_sha256": source_sha256,
            "controls_binary64": [[number.hex() for number in item] for item in controls]}
    payload = json.dumps(data, sort_keys=True, separators=(",", ":"), ensure_ascii=True).encode("ascii")
    return hashlib.sha256(payload).hexdigest()


def _input_hash(drags, coefficients, source_version, source_sha256):
    """Bind the full original request as well as the normalized field."""
    data = {"source_version": source_version, "source_sha256": source_sha256,
            "drags": drags, "coefficients": coefficients}
    try:
        payload = json.dumps(data, sort_keys=True, separators=(",", ":"),
                             ensure_ascii=True, allow_nan=False).encode("ascii")
    except (TypeError, ValueError, OverflowError) as exc:
        raise WorkflowError("invalid_argument", "The complete control request must be finite JSON data.") from exc
    return hashlib.sha256(payload).hexdigest()


def _prepare(controls):
    items = []
    for x, y, r, cx, cy in controls:
        if cx == 0 and cy == 0:
            continue
        x, y, r, cx, cy = map(Decimal.from_float, (x, y, r, cx, cy))
        with localcontext() as ctx:
            ctx.prec = _PRECISION
            ctx.rounding = ROUND_CEILING
            # Decimal.sqrt is correctly rounded to nearest; one outward ULP
            # encloses the true square root regardless of rounding direction.
            norm = (cx * cx + cy * cy).sqrt().next_plus()
            weight = norm / r
        items.append((x, y, r, weight))
    return items


def _root_box(items):
    with localcontext() as ctx:
        ctx.prec, ctx.rounding = _PRECISION, ROUND_FLOOR
        left = min(x - r for x, y, r, weight in items)
        top = min(y - r for x, y, r, weight in items)
    with localcontext() as ctx:
        ctx.prec, ctx.rounding = _PRECISION, ROUND_CEILING
        right = max(x + r for x, y, r, weight in items)
        bottom = max(y + r for x, y, r, weight in items)
    return left, top, right, bottom


def _tile_upper(box, items):
    x0, y0, x1, y1 = box
    total = Decimal(0)
    for x, y, radius, weight in items:
        with localcontext() as ctx:
            ctx.prec, ctx.rounding = _PRECISION, ROUND_FLOOR
            dx = max(Decimal(0), x0 - x, x - x1)
            dy = max(Decimal(0), y0 - y, y - y1)
            distance2 = dx * dx + dy * dy
            low = max(Decimal(0), distance2.sqrt().next_minus()) / radius
        if low >= 1:
            continue
        with localcontext() as ctx:
            ctx.prec, ctx.rounding = _PRECISION, ROUND_CEILING
            # Positive signed differences avoid abs() reversing rounding.
            dx = max(x - x0, x0 - x, x - x1, x1 - x)
            dy = max(y - y0, y0 - y, y - y1, y1 - y)
            distance2 = dx * dx + dy * dy
            high = min(Decimal(1), distance2.sqrt().next_plus() / radius)
            if low <= _QUARTER <= high:
                peak = _PEAK
            else:
                t = high if high < _QUARTER else low
                remainder = Decimal(1) - t
                peak = Decimal(20) * t * remainder * remainder * remainder
            total += weight * peak
    return total


def _split(box):
    x0, y0, x1, y1 = box
    with localcontext() as ctx:
        ctx.prec = _PRECISION
        split_x = x1 - x0 >= y1 - y0
        if split_x:
            middle = (x0 + x1) / 2
            if not x0 < middle < x1:
                return None
            return ((x0, y0, middle, y1), (middle, y0, x1, y1))
        middle = (y0 + y1) / 2
        if not y0 < middle < y1:
            return None
        return ((x0, y0, x1, middle), (x0, middle, x1, y1))


def certify_gradient(drags, coefficients, source_version, source_sha256, max_children=2048):
    """Bound ||Jacobian|| over the analytic field, or report unverified.

    All float inputs are normalized to binary64 before exact Decimal conversion.
    Closed tiles partition an outward root box; outside it all kernels vanish.
    A budget or precision exhaustion is never treated as certification.
    """
    controls = _inputs(drags, coefficients, source_version, source_sha256, max_children)
    digest = _field_hash(controls, source_version, source_sha256)
    request_digest = _input_hash(drags, coefficients, source_version, source_sha256)
    items = _prepare(controls)
    if not items:
        upper, children, reason, box = Decimal(0), 0, "zero_field", None
    else:
        box = _root_box(items)
        # Unary minus would round Decimal to the ambient context; copy_negate
        # keeps the entire outward bound in the max-priority queue.
        queue = [(_tile_upper(box, items).copy_negate(), 0, box)]
        children, reason = 0, "budget_exhausted"
        while queue[0][0].copy_negate() > _CERTIFICATION_THRESHOLD and children + 2 <= max_children:
            _, _, tile = heapq.heappop(queue)
            halves = _split(tile)
            if halves is None:
                # Keep the unresolved parent's upper bound in the covering set.
                heapq.heappush(queue, (_tile_upper(tile, items).copy_negate(), children, tile))
                reason = "precision_exhausted"
                break
            for child in halves:
                children += 1
                heapq.heappush(queue, (_tile_upper(child, items).copy_negate(), children, child))
        upper = queue[0][0].copy_negate()
        if upper <= _CERTIFICATION_THRESHOLD:
            reason = "certified"
    # Float conversion rounds to nearest, so expose only an outward float.
    # The Decimal string is the authoritative value used for the decision.
    float_upper = math.nextafter(float(upper), math.inf) if upper else 0.0
    if not math.isfinite(float_upper):
        float_upper = None
    return {"certified": upper <= _CERTIFICATION_THRESHOLD, "reason": reason,
            "upper_decimal": str(upper), "upper_float_outward": float_upper,
            "threshold_decimal": str(_THRESHOLD), "rounding_margin_decimal": str(_ROUNDING_MARGIN),
            "certification_threshold_decimal": str(_CERTIFICATION_THRESHOLD), "field_sha256": digest,
            "input_controls_sha256": request_digest,
            "source_version": source_version, "source_sha256": source_sha256,
            "children_evaluated": children,
            "root_box_decimal": [str(value) for value in box] if box else None,
            "method": "wendland_c2_closed_tiles_decimal80_v1",
            "scope": "analytic_field_fixed_binary64_coefficients_only"}


def matches_gradient_certificate(certificate, drags, coefficients, source_version, source_sha256):
    """Check a freshly generated certificate's exact inputs and decision fields.

    A matching record is not independently a proof of its own computation;
    the caller must use the trusted certifier and verified immutable source.
    """
    try:
        controls = _inputs(drags, coefficients, source_version, source_sha256, 0)
        if not isinstance(certificate, dict) or certificate.get("certified") is not True:
            return False
        if (certificate.get("source_version") != source_version or certificate.get("source_sha256") != source_sha256
                or certificate.get("field_sha256") != _field_hash(controls, source_version, source_sha256)
                or certificate.get("input_controls_sha256") != _input_hash(drags, coefficients, source_version, source_sha256)
                or certificate.get("threshold_decimal") != str(_THRESHOLD)
                or certificate.get("rounding_margin_decimal") != str(_ROUNDING_MARGIN)
                or certificate.get("certification_threshold_decimal") != str(_CERTIFICATION_THRESHOLD)
                or certificate.get("method") != "wendland_c2_closed_tiles_decimal80_v1"):
            return False
        upper = Decimal(certificate["upper_decimal"])
        outward = certificate["upper_float_outward"]
        return (upper.is_finite() and Decimal(0) <= upper <= _CERTIFICATION_THRESHOLD
                and isinstance(outward, float) and math.isfinite(outward)
                and Decimal.from_float(outward) >= upper and outward <= float(_THRESHOLD))
    except (WorkflowError, KeyError, TypeError, ValueError, ArithmeticError):
        return False

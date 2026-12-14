"""Offline RAW or 16-bit RGB import. Preserve a verified master outside the 8-bit core."""
from importlib import import_module
from io import BytesIO
from pathlib import Path
from PIL import Image, ImageCms

from .errors import WorkflowError
from .highp import _folder, _write
from .pixel_review import checked_file
from .storage import file_digest

RAW = {".dng", ".nef", ".nrw", ".cr2", ".cr3", ".arw", ".raf", ".rw2", ".orf", ".pef", ".srw"}
MAX_PIXELS = 100_000_000


def raw_capabilities():
    """Probe real decoder imports only on request, not on every UI startup."""
    unavailable = []
    for name in ("numpy", "tifffile", "rawpy", "cv2"):
        try:
            import_module(name)
        except (ImportError, OSError, RuntimeError, ValueError, AttributeError):
            # Optional native wheels can exist even if a required DLL is missing.
            unavailable.append(name)
    common = "numpy" not in unavailable and "tifffile" not in unavailable
    return {
        "formats": {
            "camera_raw": common and "rawpy" not in unavailable,
            "tiff16": common,
            "png16": common and "cv2" not in unavailable,
        },
        "unavailable_modules": unavailable,
    }


def _check(condition, message):
    if not condition:
        raise WorkflowError("invalid_high_depth_input", message)


def _read_rgb(path, np, tifffile):
    suffix = path.suffix.lower()
    if suffix in RAW:
        import rawpy
        with rawpy.imread(str(path)) as raw:
            _check(0 < raw.sizes.height*raw.sizes.width <= MAX_PIXELS, "RAW 尺寸超出限制。")
            pixels = raw.postprocess(use_camera_wb=True, no_auto_bright=True, output_bps=16,
                                     output_color=rawpy.ColorSpace.sRGB, gamma=(2.4, 12.92))
        return pixels, None, 1, dict(engine="rawpy", version=rawpy.__version__, camera_wb=True,
                                     gamma=[2.4, 12.92], auto_bright=False, orientation="LibRaw")
    if suffix in {".tiff", ".tif"}:
        with tifffile.TiffFile(path) as tif:
            _check(len(tif.pages) == 1, "只接受单页 RGB TIFF。")
            page = tif.pages[0]
            _check(page.photometric == 2 and page.samplesperpixel == 3 and page.bitspersample == 16
                   and page.planarconfig == 1 and page.imagewidth * page.imagelength <= MAX_PIXELS
                   and not page.subifds, "只接受交错存储的 16 位 RGB TIFF。")
            icc = page.tags.valueof(34675)
            orientation = int(page.tags.valueof(274, 1))
            return page.asarray(), icc, orientation, dict(engine="tifffile", version=tifffile.__version__)
    _check(suffix == ".png", "支持相机 RAW、16 位 RGB PNG 或单页 RGB TIFF。")
    import cv2
    with path.open("rb") as f:
        header = f.read(26)
    with Image.open(path) as png:
        _check(png.format == "PNG" and header[24:26] == bytes([16, 2]) and png.n_frames == 1
               and "transparency" not in png.info and png.width*png.height <= MAX_PIXELS,
               "只接受无透明通道的单帧 RGB16 PNG。")
        orientation = png.getexif().get(274, 1)
        icc = png.info.get("icc_profile")
        if not icc and "srgb" not in png.info:
            _check(abs(png.info.get("gamma", .45455)-.45455) < .001 and "chromaticity" not in png.info,
                   "请先在色彩管理软件中导出带 ICC 的 RGB16 PNG。")
    bgr = cv2.imdecode(np.fromfile(path, dtype=np.uint8), cv2.IMREAD_UNCHANGED)
    _check(bgr is not None and bgr.ndim == 3, "无法解码 RGB16 PNG。")
    return bgr[:, :, ::-1], icc, orientation, dict(engine="opencv", version=cv2.__version__)


def _oriented(a, code):
    _check(type(code) is int and 1 <= code <= 8, "方向标记异常。")
    if code > 4:
        a = a.transpose(1, 0, 2)
    if code in (2, 3, 6, 7):
        a = a[:, ::-1]
    if code in (3, 4, 7, 8):
        a = a[::-1, :]
    return a


def raw_prepare(source, job, source_sha256=None):
    path, sha = checked_file(source, source_sha256)
    root = _folder(job, new=True)
    try:
        import numpy as np
        import tifffile
        pixels, icc, orientation, recipe = _read_rgb(path, np, tifffile)
        _check(pixels.dtype == np.uint16 and pixels.ndim == 3 and pixels.shape[2] == 3,
               "请提供无损 16 位 RGB 数据。")
        pixels = np.ascontiguousarray(_oriented(pixels, orientation))
        assumed = not icc and path.suffix.lower() not in RAW
        if icc:
            _check(ImageCms.ImageCmsProfile(BytesIO(icc)).profile.xcolor_space.strip() == "RGB",
                   "嵌入配置不是 RGB。")
        else:
            icc = ImageCms.ImageCmsProfile(ImageCms.createProfile("sRGB")).tobytes()
    except ImportError as exc:
        raise WorkflowError("missing_adapter", "请安装 raw-input 可选组件。") from exc
    except WorkflowError:
        raise
    except Exception as exc:
        raise WorkflowError("raw_decode_failed", "无法读取，请核对编解码器、文件和色彩配置。") from exc
    checked_file(path, sha)
    master, working = root/"master16.tif", root/"working8.png"
    root.mkdir()
    with master.open("xb") as f:
        tifffile.imwrite(f, pixels, photometric="rgb", metadata=None, iccprofile=icc)
    with tifffile.TiffFile(master) as tif:
        _check(tif.pages[0].tags.valueof(34675) == icc and np.array_equal(tif.asarray(), pixels),
               "16 位母版写入校验失败。")
    # Round each unsigned sample to its nearest 8-bit code, avoiding integer overflow.
    preview = np.empty(pixels.shape, np.uint8)
    for y in range(0, len(pixels), 256):
        preview[y:y+256] = (pixels[y:y+256].astype(np.uint32)+128)//257
    with working.open("xb") as f:
        Image.fromarray(preview).save(f, format="PNG", icc_profile=icc)
    with Image.open(working) as readback:
        _check(readback.info.get("icc_profile") == icc and np.array_equal(np.asarray(readback), preview),
               "8 位工作副本校验失败。")
    checked_file(path, sha)
    result = dict(source=str(path), source_sha256=sha, master=str(master), master_sha256=file_digest(master),
                  working=str(working), working_sha256=file_digest(working), dimensions=list(pixels.shape[1::-1]),
                  engine=recipe, orientation=orientation, srgb_assumed=assumed, verified=True,
                  core_bits=8, master_bits=16, original_embedded=False)
    _write(root/"import.json", result)
    return result

"""Check offline depth import in a clean build and in the frozen Windows core."""
import argparse
import hashlib
import importlib.metadata
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile


ROOT = Path(__file__).resolve().parents[1]


def require(condition, message):
    if not condition:
        raise RuntimeError(message)


def preflight():
    """Fail before touching upstream or starting Cargo if build inputs are incomplete."""
    pins = (ROOT / "requirements-build.txt").read_text(encoding="utf-8-sig")
    failures = []
    for line in pins.splitlines():
        line = line.partition("#")[0].strip()
        if not line:
            continue
        package, version = line.split("==", 1)
        try:
            found = importlib.metadata.version(package)
        except importlib.metadata.PackageNotFoundError:
            found = "missing"
        if version != found:
            failures.append(f"{package} needs {version}, found {found}")
    require(not failures, "Install requirements-build.txt. " + ", ".join(failures))
    sys.path.insert(0, str(ROOT))
    from natural_shaping.raw_adapter import raw_capabilities
    require_formats(raw_capabilities())


def require_formats(probe):
    expected = ("camera_raw", "tiff16", "png16")
    require(all(probe.get("formats", {}).get(name) is True for name in expected),
            f"Decoder check failed. {probe}")


def make_dng(path):
    """Create a tiny Bayer DNG, with no dependency on user photos."""
    import numpy as np
    import tifffile
    tags = [
        (50706, "B", 4, (1, 4, 0, 0), False),
        (50707, "B", 4, (1, 1, 0, 0), False),
        (50708, "s", 0, "NS Test Sensor", False),
        (33421, "H", 2, (2, 2), False),
        (33422, "B", 4, (0, 1, 1, 2), False),
        (50714, "H", 1, 0, False),
        (50717, "I", 1, 4095, False),
        (50721, "2i", 9, (1, 1, 0, 1, 0, 1, 0, 1, 1, 1, 0, 1, 0, 1, 0, 1, 1, 1), False),
        (50728, "2I", 3, (1, 1, 1, 1, 1, 1), False),
        (50778, "H", 1, 21, False),
    ]
    pixels = np.arange(96*128, dtype=np.uint16).reshape(96, 128) % 4096
    tifffile.imwrite(path, pixels, photometric=32803, metadata=None, extratags=tags)


def check_core(core, folder):
    import cv2
    import numpy as np
    from PIL import Image
    import rawpy
    import tifffile

    env = os.environ.copy()
    for name in ("PYTHONHOME", "PYTHONPATH"):
        env.pop(name, None)
    env["PYTHONNOUSERSITE"] = "1"

    def request(operation, **data):
        result = subprocess.run(
            [str(core), "request"], input=json.dumps({"op": operation, **data}).encode("utf-8"),
            cwd=folder, env=env, capture_output=True, timeout=90,
        )
        if not result.stdout:
            raise RuntimeError(f"{operation} produced no response (exit {result.returncode})")
        reply = json.loads(result.stdout)
        require(result.returncode == 0 and reply.get("ok"), f"{operation} failed. {reply.get('error')}")
        return reply["result"]

    caps = request("capabilities")
    require("raw_prepare" in caps["operations"] and caps.get("raw_input_probe") == "raw_capabilities",
            "The supplied core does not support the current RAW protocol.")
    require_formats(request("raw_capabilities"))

    dng = folder / "sensor.dng"
    make_dng(dng)
    with rawpy.imread(str(dng)) as sensor:
        decoded = sensor.postprocess(use_camera_wb=True, no_auto_bright=True, output_bps=16,
                                     output_color=rawpy.ColorSpace.sRGB, gamma=(2.4, 12.92))
    pixels = np.random.default_rng(512).integers(0, 65536, (35, 40, 3), dtype=np.uint16)
    tiff, png = folder / "母版.tif", folder / "rgb16.png"
    tifffile.imwrite(tiff, pixels, photometric="rgb", metadata=None)
    ok, encoded = cv2.imencode(".png", pixels[:, :, ::-1])
    require(ok, "Could not create synthetic PNG16")
    png.write_bytes(encoded.tobytes())

    for source, expected in ((dng, decoded), (tiff, pixels), (png, pixels)):
        before = hashlib.sha256(source.read_bytes()).hexdigest()
        job = folder / source.stem
        result = request("raw_prepare", source=str(source), job=str(job), source_sha256=before)
        require(result["verified"] and result["master_bits"] == 16 and result["core_bits"] == 8,
                "High-depth verification missing")
        require(hashlib.sha256(source.read_bytes()).hexdigest() == before, "Input changed")
        master = tifffile.imread(job / "master16.tif")
        require(master.dtype == np.uint16 and np.any(master % 257 != 0), "Lost low bits")
        np.testing.assert_array_equal(master, expected)
        with Image.open(job / "working8.png") as working:
            require(working.mode == "RGB" and working.info.get("icc_profile"), "Missing working profile")
            np.testing.assert_array_equal(np.asarray(working), np.rint(expected / 257).astype(np.uint8))
        print(f"{source.suffix} master16 + working8 verified")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--preflight", action="store_true")
    mode.add_argument("--core", type=Path)
    args = parser.parse_args()
    if args.preflight:
        preflight()
    else:
        with tempfile.TemporaryDirectory(prefix="depth-smoke-") as root:
            check_core(args.core.resolve(strict=True), Path(root).resolve())

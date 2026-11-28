"""Owned CPU noise-reduction process; no desktop document or model is touched."""

from pathlib import Path
import tempfile

from PIL import Image

from .photocraft import AdapterError, _ServeProcess


def reduce_noise(cli, image, parameters, scratch_root, timeout=60):
    """Return one native-size crop processed by PhotoCraft's guided filter.

    The caller owns native responsibility/protection and ICC restoration. This
    adapter accepts opaque crops only, so hidden transparent RGB cannot become
    a colour guide for neighbouring opaque pixels.
    """
    cli = Path(cli).expanduser().resolve()
    if not cli.is_file():
        raise AdapterError("The configured PhotoCraft CLI does not exist")
    if image.getchannel("A").getextrema() != (255, 255):
        raise AdapterError("The guided-filter adapter requires an opaque crop")
    scratch_root = Path(scratch_root)
    scratch_root.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="noise-", dir=scratch_root) as temporary:
        root = Path(temporary)
        image.save(root / "input.png", icc_profile=image.info.get("icc_profile"))
        with _ServeProcess([str(cli)], root, timeout) as process:
            process.call("doc.open", {"path": "input.png"})
            process.call("engine.execute", {"command": "filter.noise.reduceNoise", "params": parameters})
            process.call("doc.save", {"path": "output.png"})
        with Image.open(root / "output.png") as output:
            output.load()
            if output.size != image.size or output.mode not in ("RGB", "RGBA"):
                raise AdapterError("The CPU filter changed the crop's size or raster format")
            result = output.convert("RGBA")
        if result.getchannel("A").getextrema() != (255, 255):
            raise AdapterError("The CPU filter changed the opaque crop's alpha")
        result.info = dict(image.info)
        return result

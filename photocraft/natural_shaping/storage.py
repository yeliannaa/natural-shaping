"""Small atomic JSON and content-addressed storage; no editor integration."""

import contextlib
import datetime
import errno
import hashlib
import json
import os
from pathlib import Path
import shutil
import stat
import tempfile
from time import sleep
import uuid

from .errors import WorkflowError


def now():
    return datetime.datetime.now(datetime.timezone.utc).isoformat(timespec="milliseconds")


def identifier(prefix):
    return prefix + "-" + uuid.uuid4().hex


def digest(data):
    return hashlib.sha256(data).hexdigest()


def file_digest(path):
    result = hashlib.sha256()
    with Path(path).open("rb") as stream:
        for block in iter(lambda: stream.read(1024 * 1024), b""):
            result.update(block)
    return result.hexdigest()


def safe_path(root, relative):
    """Reject absolute paths, traversal and symlinks leaving a project."""
    relative = Path(relative)
    if relative.is_absolute() or ".." in relative.parts:
        raise WorkflowError("invalid_path", "Project references must be relative paths without '..'.")
    root = Path(root).resolve()
    result = (root / relative).resolve()
    if not result.is_relative_to(root):
        raise WorkflowError("invalid_path", "Asset reference leaves the project directory.")
    return result


def atomic_json(path, value):
    path = Path(path)
    data = (json.dumps(value, ensure_ascii=False, indent=2, allow_nan=False) + "\n").encode("utf-8")
    temporary = path.with_name("." + path.name + "." + uuid.uuid4().hex + ".tmp")
    try:
        with temporary.open("xb") as stream:
            stream.write(data)
            stream.flush()
            os.fsync(stream.fileno())
        os.replace(temporary, path)
    finally:
        temporary.unlink(missing_ok=True)


def write_new(path, data):
    """Never replace an immutable file; verify identical bytes when deduplicating."""
    path = Path(path)
    path.parent.mkdir(parents=True, exist_ok=True)
    try:
        with path.open("xb") as stream:
            stream.write(data)
            stream.flush()
            os.fsync(stream.fileno())
    except FileExistsError:
        if file_digest(path) != digest(data):
            raise WorkflowError("integrity_error", "An immutable asset has been modified: " + path.name)


def _publish_asset_no_replace(temporary, destination):
    """Make complete bytes visible atomically without replacing a destination."""
    if os.name == "nt":
        # Python's Windows os.rename fails if destination already exists.
        os.rename(temporary, destination)
    else:
        # Same-directory hard links publish atomically and fail if it exists.
        os.link(temporary, destination)


def _is_link_or_reparse(path):
    """Inspect the directory entry itself, including dangling Windows links."""
    try:
        metadata = Path(path).lstat()
    except FileNotFoundError:
        return False
    return _linked_entry(metadata)


def _linked_entry(metadata):
    attributes = getattr(metadata, "st_file_attributes", 0)
    return stat.S_ISLNK(metadata.st_mode) or bool(attributes & getattr(stat, "FILE_ATTRIBUTE_REPARSE_POINT", 0x400))


def publish_verified_copy(source, destination, expected):
    """Publish the reviewed bytes once, checking the copied file before it becomes visible."""
    if not _is_link_or_reparse(destination) and destination.is_file() and file_digest(destination) == expected:
        return
    if _is_link_or_reparse(source):
        raise ValueError("Linked preview")
    if destination.exists() or _is_link_or_reparse(destination):
        raise FileExistsError(destination)
    with tempfile.NamedTemporaryFile(prefix=".publish-review-", suffix=".tmp", dir=destination.parent, delete=False) as tmp:
        path = Path(tmp.name)
        try:
            with source.open("rb") as stream:
                shutil.copyfileobj(stream, tmp)
            tmp.close()
            if file_digest(path) != expected:
                raise ValueError("Reviewed file changed")
            try:
                _publish_asset_no_replace(path, destination)
            except FileExistsError:
                if _is_link_or_reparse(destination) or file_digest(destination) != expected:
                    raise
        finally:
            tmp.close()
            path.unlink(missing_ok=True)


def _asset_is_present(path, expected_sha, *, missing_ok=False):
    """Trust only a complete regular file, even after another writer won."""
    for delay in (0.002, 0.006, 0.018, None):
        try:
            try:
                entry = path.lstat()
            except FileNotFoundError:
                if missing_ok:
                    return False
                raise WorkflowError("integrity_error", "Published asset disappeared: " + path.name) from None
            if (_linked_entry(entry) or not stat.S_ISREG(entry.st_mode)
                    or file_digest(path) != expected_sha):
                raise WorkflowError("integrity_error", "An immutable asset has been modified: " + path.name)
            return True
        except PermissionError as exc:
            # Windows may briefly deny reads while the winning rename completes.
            # Never retry publication. Re-check the entry and digest on each read.
            if (os.name != "nt" or delay is None or exc.errno != errno.EACCES
                    or getattr(exc, "winerror", None) not in (None, 5, 32, 33)):
                raise
            missing_ok = False
            sleep(delay)


def _atomic_asset(path, data, expected_sha):
    """Publish a content-addressed asset without exposing incomplete bytes.

    A killed process can leave a uniquely named temp file. Existing destinations
    are never replaced, repaired, or deleted, including pre-existing corruption.
    """
    path = Path(path)
    path.parent.mkdir(parents=True, exist_ok=True)

    if _asset_is_present(path, expected_sha, missing_ok=True):
        return
    temporary = path.with_name("." + path.name + "." + uuid.uuid4().hex + ".tmp")
    created = False
    try:
        with temporary.open("xb") as stream:
            created = True
            if stream.write(data) != len(data):
                raise OSError("Content-addressed asset write was incomplete.")
            stream.flush()
            os.fsync(stream.fileno())
        try:
            _publish_asset_no_replace(temporary, path)
        except FileExistsError:
            # Another publisher won. Its already-visible file must be complete
            # and match the requested content; never replace a conflicting file.
            _asset_is_present(path, expected_sha)
        if os.name != "nt":
            # On POSIX persist the directory entry where the filesystem supports
            # directory fsync. Errors fail closed; a published asset may remain.
            fd = os.open(path.parent, os.O_RDONLY | getattr(os, "O_DIRECTORY", 0))
            try:
                os.fsync(fd)
            finally:
                os.close(fd)
    finally:
        if created:
            temporary.unlink(missing_ok=True)


def write_immutable_atomic(path, data):
    """Publish complete immutable bytes without replacing an existing entry.

    The caller remains responsible for binding the path to a trusted parent
    directory. Publication and manifest updates are separate transactions;
    an unindexed complete record can remain after an interrupted operation.
    """
    _atomic_asset(path, data, digest(data))


def put_asset(root, data, extension=".png"):
    # Establish the parent before resolving the target. On Windows a concurrent
    # first-time directory creation can otherwise produce inconsistent resolved
    # path forms during safe_path's containment check.
    root = Path(root).resolve()
    (root / "assets").mkdir(parents=True, exist_ok=True)
    sha = digest(data)
    if not isinstance(extension, str):
        raise WorkflowError("invalid_path", "Asset extension must be a string.")
    name = sha + extension
    if "/" in name or "\\" in name or Path(name).name != name:
        raise WorkflowError("invalid_path", "Asset extension cannot contain a path.")
    relative = "assets/" + name
    # Resolve the parent for containment, but never resolve the final entry:
    # otherwise an in-project symlink would be mistaken for a regular file.
    directory = safe_path(root, "assets")
    _atomic_asset(directory / name, data, sha)
    return {"asset": relative, "sha256": sha}


def verify_asset(root, record):
    path = safe_path(root, record["asset"])
    if not path.is_file() or file_digest(path) != record["sha256"]:
        raise WorkflowError("integrity_error", "An immutable project asset is missing or changed: " + record["asset"])
    return path


@contextlib.contextmanager
def project_lock(root):
    """OS-owned lock released even if a GUI cancels/kills the worker process.

    The lock file is persistent. Unlinking it would allow two processes to lock
    different inodes under the same pathname on POSIX, so it is never removed.
    """
    path = safe_path(root, ".natural-shaping.lock")
    try:
        stream = path.open("a+b", buffering=0)
    except OSError as exc:
        raise WorkflowError("lock_failed", "Could not open the project lock: " + str(exc))
    acquired = False
    try:
        stream.seek(0)
        try:
            if os.name == "nt":
                import msvcrt
                msvcrt.locking(stream.fileno(), msvcrt.LK_NBLCK, 1)
            else:
                import fcntl
                fcntl.flock(stream.fileno(), fcntl.LOCK_EX | fcntl.LOCK_NB)
            acquired = True
        except OSError as exc:
            if exc.errno in (errno.EACCES, errno.EAGAIN, errno.EDEADLK):
                raise WorkflowError("project_busy", "Another operation is using this project. Retry after it finishes or is cancelled.")
            raise WorkflowError("lock_failed", "Could not acquire the project lock: " + str(exc))
        # Windows permits locking bytes beyond EOF. Initialize only after
        # acquiring ownership: two first-time callers must not race a write to
        # byte zero while the other caller already owns that region.
        if os.fstat(stream.fileno()).st_size == 0:
            stream.write(b"\0")
        yield
    finally:
        try:
            if acquired:
                stream.seek(0)
                try:
                    if os.name == "nt":
                        import msvcrt
                        msvcrt.locking(stream.fileno(), msvcrt.LK_UNLCK, 1)
                    else:
                        import fcntl
                        fcntl.flock(stream.fileno(), fcntl.LOCK_UN)
                except OSError:
                    # Closing the handle below also releases the OS lock.
                    pass
        finally:
            stream.close()

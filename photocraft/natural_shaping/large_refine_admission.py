"""Unwired prototype for large saved-mask refinement admission on Windows.

Not called by existing operations or the GUI. A lease coordinates only callers
using this exact Windows-session mutex and does not reserve system resources.
"""
from contextlib import contextmanager
from dataclasses import dataclass
import ctypes
from ctypes import wintypes
import os
from pathlib import Path
import shutil
import tempfile
import threading

from .errors import WorkflowError

GIB = 1024 ** 3
MIN_PHYSICAL = 8 * GIB
MIN_SYSTEM_COMMIT = 8 * GIB
MIN_PROCESS_COMMIT = 8 * GIB
MIN_DISK = 4 * GIB
MAX_SOURCE_PIXELS = 64_000_000
SMALL_SOURCE_PIXELS = 8_000_000
MUTEX_NAME = r"Local\NaturalShaping-SavedRasterRefine-v1"
_local_guard = threading.Lock()
_cleanup_poisoned = False


@dataclass(frozen=True)
class Snapshot:
    physical_available: int
    system_commit_available: int
    process_commit_available: int
    project_disk_free: int
    temporary_disk_free: int


class _MemoryStatus(ctypes.Structure):
    _fields_ = [("length", wintypes.DWORD), ("memory_load", wintypes.DWORD),
        ("physical_total", ctypes.c_ulonglong), ("physical_available", ctypes.c_ulonglong),
        ("pagefile_total", ctypes.c_ulonglong), ("pagefile_available", ctypes.c_ulonglong),
        ("virtual_total", ctypes.c_ulonglong), ("virtual_available", ctypes.c_ulonglong),
        ("extended_virtual_available", ctypes.c_ulonglong)]


class _PerformanceInformation(ctypes.Structure):
    _fields_ = [("size", wintypes.DWORD), ("commit_total", ctypes.c_size_t),
        ("commit_limit", ctypes.c_size_t), ("commit_peak", ctypes.c_size_t),
        ("physical_total", ctypes.c_size_t), ("physical_available", ctypes.c_size_t),
        ("system_cache", ctypes.c_size_t), ("kernel_total", ctypes.c_size_t),
        ("kernel_paged", ctypes.c_size_t), ("kernel_nonpaged", ctypes.c_size_t),
        ("page_size", ctypes.c_size_t), ("handle_count", wintypes.DWORD),
        ("process_count", wintypes.DWORD), ("thread_count", wintypes.DWORD)]


def _windows_kernel():
    if os.name != "nt":
        raise WorkflowError("resource_unsupported", "Large refinement admission is only prototyped on Windows.")
    try:
        kernel = ctypes.WinDLL("kernel32", use_last_error=True)
        kernel.CreateMutexW.argtypes = (ctypes.c_void_p, wintypes.BOOL, wintypes.LPCWSTR)
        kernel.CreateMutexW.restype = wintypes.HANDLE
        kernel.WaitForSingleObject.argtypes = (wintypes.HANDLE, wintypes.DWORD)
        kernel.WaitForSingleObject.restype = wintypes.DWORD
        kernel.ReleaseMutex.argtypes = (wintypes.HANDLE,)
        kernel.ReleaseMutex.restype = wintypes.BOOL
        kernel.CloseHandle.argtypes = (wintypes.HANDLE,)
        kernel.CloseHandle.restype = wintypes.BOOL
        kernel.GlobalMemoryStatusEx.argtypes = (ctypes.POINTER(_MemoryStatus),)
        kernel.GlobalMemoryStatusEx.restype = wintypes.BOOL
        return kernel
    except (OSError, AttributeError) as exc:
        raise WorkflowError("resource_unavailable", "Windows resource controls are unavailable.") from exc


def windows_snapshot(project_directory, temporary_directory=None):
    """Read current resources, without reserving memory or disk space."""
    kernel = _windows_kernel()
    try:
        memory = _MemoryStatus()
        memory.length = ctypes.sizeof(memory)
        if not kernel.GlobalMemoryStatusEx(ctypes.byref(memory)):
            raise OSError(ctypes.get_last_error(), "GlobalMemoryStatusEx")
        performance = _PerformanceInformation()
        performance.size = ctypes.sizeof(performance)
        psapi = ctypes.WinDLL("psapi", use_last_error=True)
        psapi.GetPerformanceInfo.argtypes = (ctypes.POINTER(_PerformanceInformation), wintypes.DWORD)
        psapi.GetPerformanceInfo.restype = wintypes.BOOL
        if not psapi.GetPerformanceInfo(ctypes.byref(performance), performance.size):
            raise OSError(ctypes.get_last_error(), "GetPerformanceInfo")
        if not performance.page_size or performance.commit_total > performance.commit_limit:
            raise ValueError("Invalid system commit information")
        project = Path(project_directory).resolve(strict=True)
        temp = Path(temporary_directory or tempfile.gettempdir()).resolve(strict=True)
        if not project.is_dir() or not temp.is_dir():
            raise ValueError("Resource query requires existing directories")
        # If both paths share a volume the same free space is checked twice,
        # not added or counted as two independent reserves.
        return Snapshot(memory.physical_available,
                        (performance.commit_limit - performance.commit_total) * performance.page_size,
                        memory.pagefile_available,
                        shutil.disk_usage(project).free, shutil.disk_usage(temp).free)
    except (OSError, AttributeError, TypeError, ValueError) as exc:
        raise WorkflowError("resource_unavailable", "Could not obtain a complete resource snapshot.") from exc


def _check_snapshot(snapshot):
    requirements = (("physical_available", MIN_PHYSICAL), ("system_commit_available", MIN_SYSTEM_COMMIT),
                    ("process_commit_available", MIN_PROCESS_COMMIT), ("project_disk_free", MIN_DISK),
                    ("temporary_disk_free", MIN_DISK))
    for field, minimum in requirements:
        value = getattr(snapshot, field, None)
        if isinstance(value, bool) or not isinstance(value, int) or value < 0:
            raise WorkflowError("resource_unavailable", "A required resource reading is missing or invalid.")
        if value < minimum:
            raise WorkflowError("resource_insufficient", "Available memory, commit or disk is below the large-refinement threshold.")


@contextmanager
def large_refine_lease(project_directory, source_pixels, *, _query=windows_snapshot,
                       _mutex_name=MUTEX_NAME):
    """Take a nonblocking session-scoped lease and check a fresh snapshot.

    Tests may inject a snapshot function and unique mutex name. The lease is a
    conservative admission check, not a reservation or whole-machine lock.
    """
    global _cleanup_poisoned
    if isinstance(source_pixels, bool) or not isinstance(source_pixels, int) or not SMALL_SOURCE_PIXELS < source_pixels <= MAX_SOURCE_PIXELS:
        raise WorkflowError("invalid_argument", "This prototype only covers sources over 8 MP and at most 64 MP.")
    if not isinstance(_mutex_name, str) or not _mutex_name.startswith("Local\\") or len(_mutex_name) > 200:
        raise WorkflowError("invalid_argument", "The Windows-session mutex name is invalid.")
    if not _local_guard.acquire(blocking=False):
        raise WorkflowError("resource_busy", "Another local large-refinement lease is active.")
    kernel = handle = None
    acquired = False
    primary = None
    try:
        if _cleanup_poisoned:
            raise WorkflowError("resource_unavailable", "A previous resource lease could not be cleaned up; restart this process.")
        kernel = _windows_kernel()
        handle = kernel.CreateMutexW(None, False, _mutex_name)
        if not handle:
            raise WorkflowError("resource_unavailable", "Could not open the large-refinement mutex.")
        result = kernel.WaitForSingleObject(handle, 0)
        if result == 258:  # WAIT_TIMEOUT
            raise WorkflowError("resource_busy", "Another large refinement is active in this Windows session.")
        if result not in (0, 0x80):  # WAIT_OBJECT_0, WAIT_ABANDONED_0
            raise WorkflowError("resource_unavailable", "Could not acquire the large-refinement mutex.")
        acquired = True
        try:
            snapshot = _query(project_directory)
        except WorkflowError:
            raise
        except Exception as exc:
            raise WorkflowError("resource_unavailable", "Could not obtain a complete resource snapshot.") from exc
        _check_snapshot(snapshot)
        yield {"snapshot": snapshot, "prior_owner_abandoned": result == 0x80,
               "scope": "large_refine_callers_in_this_windows_session_only",
               "memory_or_disk_reserved": False}
    except BaseException as exc:
        primary = exc
        raise
    finally:
        # Cleanup problems must be visible and must not be mistaken for a
        # successful lease. Preserve the original operation exception when one
        # is already propagating; attach cleanup evidence as an exception note.
        failures = []
        try:
            if handle and kernel:
                if acquired:
                    try:
                        if not kernel.ReleaseMutex(handle):
                            failures.append("mutex release failed")
                    except Exception:
                        failures.append("mutex release failed")
                try:
                    if not kernel.CloseHandle(handle):
                        failures.append("mutex handle close failed")
                except Exception:
                    failures.append("mutex handle close failed")
            if failures:
                _cleanup_poisoned = True
        finally:
            _local_guard.release()
        if failures:
            note = "Resource lease cleanup failed: " + ", ".join(failures) + "; further leases in this process are disabled."
            if primary is None:
                raise WorkflowError("resource_cleanup_failed", note)
            primary._large_refine_cleanup_failed = True
            primary.add_note(note)

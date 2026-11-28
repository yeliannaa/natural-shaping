"""Durable model queue, independent of the editor and native workbench.

One OS-locked worker owns one local and one cloud lane. A queued task is explicit
authorization to run its immutable provider snapshot; no provider fallback is
invented. Codex bridge jobs wait for external completion without holding a lane.
"""

import argparse
import contextlib
import copy
import datetime
import inspect
import json
import math
import os
from pathlib import Path
import re
import secrets
import subprocess
import sys
import threading
import time

from .errors import WorkflowError
from .images import load_image, png_bytes
from .project import Project
from .storage import (atomic_json, digest, file_digest, identifier, now, project_lock,
                      safe_path, write_new)


OPERATIONS = {"model_config_get", "model_config_save", "model_probe", "generation_enqueue",
              "generation_status", "generation_pause", "generation_resume", "generation_cancel",
              "generation_retry", "generation_claim", "generation_complete", "generation_fail"}
TERMINAL = {"cancelled", "failed", "succeeded"}
RESTARTABLE = {"queued", "running", "pausing", "cancelling", "importing"}
LANES = ("local", "cloud")


def _providers():
    from . import model_providers
    return model_providers


def _json(value):
    return (json.dumps(value, ensure_ascii=False, indent=2, allow_nan=False) + "\n").encode("utf-8")


def _age(timestamp):
    if not timestamp:
        return float("inf")
    try:
        return (datetime.datetime.now(datetime.timezone.utc) - datetime.datetime.fromisoformat(timestamp)).total_seconds()
    except (ValueError, TypeError):
        return float("inf")


def _message(task, text):
    """Provider diagnostics must not persist a referenced API key."""
    text = str(text)
    environment = task.get("parameters", {}).get("api_key_env")
    secret = os.environ.get(environment, "") if isinstance(environment, str) else ""
    if secret:
        text = text.replace(secret, "[redacted]")
    return text[:2000]


class GenerationQueue:
    def __init__(self, model_root, *, auto_start=True):
        if not isinstance(model_root, (str, os.PathLike)) or not str(model_root).strip():
            raise WorkflowError("invalid_argument", "model_root must be an independent user-data directory.")
        self.root = Path(model_root).expanduser().resolve()
        self.root.mkdir(parents=True, exist_ok=True)
        self.queue_path = safe_path(self.root, "queue.json")
        self.config_path = safe_path(self.root, "config.json")
        self.auto_start = auto_start
        for name in ("locks/queue", "locks/worker", "locks/worker-start", "tasks"):
            safe_path(self.root, name).mkdir(parents=True, exist_ok=True)

    @contextlib.contextmanager
    def _locked(self):
        deadline = time.monotonic() + 5
        while True:
            lock = project_lock(safe_path(self.root, "locks/queue"))
            try:
                lock.__enter__()
                break
            except WorkflowError as exc:
                if exc.code != "project_busy" or time.monotonic() >= deadline:
                    raise
                time.sleep(.01)
        try:
            if self.queue_path.exists():
                try:
                    state = json.loads(self.queue_path.read_text(encoding="utf-8"))
                except (OSError, ValueError) as exc:
                    raise WorkflowError("invalid_queue", "Could not read the durable queue: " + str(exc))
                if state.get("schema_version") != 1:
                    raise WorkflowError("unsupported_schema", "Unsupported generation queue schema.")
            else:
                state = {"schema_version": 1, "tasks": [], "lanes": {x: {"paused": False} for x in LANES},
                         "worker": {}, "events": []}
            yield state
        finally:
            lock.__exit__(*sys.exc_info())

    def _save(self, state):
        atomic_json(self.queue_path, state)

    @staticmethod
    def _event(state, event_type, **fields):
        state["events"].append({"id": identifier("event"), "type": event_type, "at": now(), **fields})
        state["events"] = state["events"][-500:]

    @staticmethod
    def _find(state, task_id):
        for task in state["tasks"]:
            if task["id"] == task_id:
                return task
        raise WorkflowError("task_not_found", "Unknown generation task: " + str(task_id))

    def _public(self, task):
        result = copy.deepcopy(task)
        result.pop("claim", None)
        result.pop("completion", None)
        result.pop("worker_id", None)
        return result

    def config_get(self):
        with self._locked():
            if self.config_path.exists():
                try:
                    raw = json.loads(self.config_path.read_text(encoding="utf-8"))
                except (OSError, ValueError):
                    raise WorkflowError("invalid_config", "Model configuration is invalid; restore it from the model settings.")
                config = _providers().validate_config(raw)
            else:
                config = _providers().validate_config(_providers().default_config())
                atomic_json(self.config_path, config)
            return {"config": config}

    def config_save(self, config):
        config = _providers().validate_config(config)
        with self._locked():
            atomic_json(self.config_path, config)
        return {"config": config}

    def probe(self, provider_id):
        config = self.config_get()["config"]
        profile = next((x for x in config["providers"] if x["id"] == provider_id), None)
        if profile is None:
            raise WorkflowError("provider_not_found", "Unknown model profile.")
        return {"provider_id": provider_id, **_providers().probe_provider(profile)}

    def _store_task(self, snapshot, group_id, profile, prompt, *, retry_of=None, input_bytes=None):
        reference_images = snapshot.get("reference_images", [])
        _providers().reference_capability(profile, reference_images, required=True)
        task_id = identifier("task")
        directory = safe_path(self.root, "tasks/" + task_id)
        directory.mkdir()
        job = snapshot["job"]
        source_path = Path(job["input_path"])
        input_bytes = source_path.read_bytes() if input_bytes is None else input_bytes
        if digest(input_bytes) != job["input_image"]["sha256"]:
            raise WorkflowError("integrity_error", "Generation input changed during snapshot preparation.")
        write_new(directory / "input.png", input_bytes)
        references = []
        for index, original in enumerate(reference_images):
            item = copy.deepcopy(original)
            payload = Path(item["image_path"]).read_bytes()
            if digest(payload) != item["image"]["sha256"]:
                raise WorkflowError("aesthetic_reference_changed", "Selected reference pixels changed while preparing the generation task.")
            reference_path = directory / ("reference-" + str(index + 1) + ".png")
            write_new(reference_path, payload)
            item["image_path"] = str(reference_path)
            references.append(item)
        kind = profile.get("kind", profile.get("type"))
        lane = "local" if kind == "qwen_ncnn" else "cloud"
        task = {"id": task_id, "group_id": group_id, "project": snapshot["project"],
                "project_id": snapshot["project_id"], "job_id": job["id"], "base_version": job["base_version"],
                "base_sha256": job["base_sha256"], "provider_id": profile["id"], "kind": kind, "lane": lane,
                "prompt": prompt, "parameters": copy.deepcopy(profile), "input_path": str(directory / "input.png"),
                "input_sha256": digest(input_bytes), "target_size": copy.deepcopy(job["target_size"]),
                "created_at": now(), "updated_at": now(), "status": "waiting_external" if kind == "codex_bridge" else "queued",
                "attempts": [], "progress": {"stage": "waiting_external" if kind == "codex_bridge" else "queued"},
                "stale": snapshot["current_version"] != job["base_version"], "retry_of": retry_of}
        if references:
            task["reference_images"] = references
            task["reference_manifest_sha256"] = snapshot["reference_manifest_sha256"]
            _providers().reference_inputs(task)
        snapshot_fields = ("id", "group_id", "project", "project_id", "job_id", "base_version", "base_sha256",
                           "provider_id", "kind", "lane", "prompt", "parameters", "input_path", "input_sha256",
                           "target_size", "created_at", "retry_of")
        immutable = {key: task[key] for key in snapshot_fields}
        if references:
            immutable.update({"reference_images": references, "reference_manifest_sha256": task["reference_manifest_sha256"]})
        write_new(directory / "task.json", _json(immutable))
        task["snapshot_sha256"] = file_digest(directory / "task.json")
        task["request_path"] = str(directory / "task.json")
        return task

    def _verify_task(self, task):
        directory = safe_path(self.root, "tasks/" + task["id"])
        immutable_path = safe_path(self.root, "tasks/" + task["id"] + "/task.json")
        if not immutable_path.is_file() or file_digest(immutable_path) != task["snapshot_sha256"]:
            raise WorkflowError("integrity_error", "Generation task snapshot is missing or modified.")
        immutable = json.loads(immutable_path.read_text(encoding="utf-8"))
        if any(task.get(key) != value for key, value in immutable.items()):
            raise WorkflowError("integrity_error", "Generation task scope or parameters were changed.")
        input_path = safe_path(self.root, "tasks/" + task["id"] + "/input.png")
        if str(input_path) != task["input_path"] or not input_path.is_file() or file_digest(input_path) != task["input_sha256"]:
            raise WorkflowError("integrity_error", "Generation input hash no longer matches the prepared job.")
        _providers().reference_inputs(task)
        _providers().reference_capability(task["parameters"], task.get("reference_images", []), required=True)
        snapshot = Project(task["project"]).generation_job_snapshot(task["job_id"])
        job = snapshot["job"]
        if (snapshot["project_id"] != task["project_id"] or job["base_version"] != task["base_version"]
                or job["base_sha256"] != task["base_sha256"] or job["input_image"]["sha256"] != task["input_sha256"]):
            raise WorkflowError("integrity_error", "Generation task no longer matches its source project/job.")
        if task.get("reference_images"):
            from .execution import Execution
            execution = Execution(Project(task["project"]))
            execution._load()
            bound = execution._execution(job.get("execution_id"))
            clean = [{key: value for key, value in item.items() if key != "image_path"} for item in task["reference_images"]]
            if bound.get("references") != clean or bound.get("reference_manifest_sha256") != task.get("reference_manifest_sha256"):
                raise WorkflowError("integrity_error", "Generation image references no longer match the confirmed execution.")
            snapshot["reference_images"] = copy.deepcopy(task["reference_images"])
            snapshot["reference_manifest_sha256"] = task["reference_manifest_sha256"]
        return snapshot

    def enqueue(self, project, job_id, provider_ids, prompt, expected_version):
        if not isinstance(prompt, str) or not prompt.strip() or len(prompt) > 20000:
            raise WorkflowError("invalid_argument", "Write a generation prompt of 1 to 20000 characters.")
        if not isinstance(provider_ids, list) or not provider_ids or any(not isinstance(x, str) for x in provider_ids) or len(set(provider_ids)) != len(provider_ids):
            raise WorkflowError("invalid_argument", "Choose distinct provider_ids for this generation group.")
        if not isinstance(expected_version, str) or not expected_version:
            raise WorkflowError("expected_version_required", "Confirm the current master before queuing a generation task.")
        config = self.config_get()["config"]
        profiles = []
        for provider_id in provider_ids:
            profile = next((x for x in config["providers"] if x["id"] == provider_id), None)
            if profile is None or not profile.get("enabled"):
                raise WorkflowError("provider_unavailable", "The selected model profile is missing or disabled: " + provider_id)
            profiles.append(profile)
        snapshot = Project(project).generation_job_snapshot(job_id, expected_version)
        group_id = identifier("group")
        with self._locked() as state:
            tasks = [self._store_task(snapshot, group_id, profile, prompt.strip()) for profile in profiles]
            for task in tasks:
                if state["lanes"][task["lane"]]["paused"]:
                    task["status"] = "paused"
                state["tasks"].append(task)
                self._event(state, "task_enqueued", task_id=task["id"], group_id=group_id)
            self._save(state)
        self.ensure_worker()
        return {"group_id": group_id, "tasks": [self._public(x) for x in tasks]}

    def _worker_running(self):
        try:
            # The short-lived probe and startup share a guard, so a new worker
            # never mistakes a probe for the long-lived worker lock owner.
            with project_lock(safe_path(self.root, "locks/worker-start")):
                with project_lock(safe_path(self.root, "locks/worker")):
                    return False
        except WorkflowError as exc:
            if exc.code == "project_busy":
                return True
            raise

    def ensure_worker(self):
        if not self.auto_start or self._worker_running():
            return
        with self._locked() as state:
            needed = any(x["status"] in ("queued", "running", "pausing", "cancelling", "importing") for x in state["tasks"])
            if not needed or _age(state["worker"].get("launch_started_at")) < 8:
                return
            state["worker"]["launch_started_at"] = now()
            self._save(state)
        if getattr(sys, "frozen", False):
            command = [sys.executable, "worker", "--model-root", str(self.root)]
        else:
            command = [sys.executable, "-B", "-m", "natural_shaping", "worker", "--model-root", str(self.root)]
        environment = os.environ.copy()
        package_root = str(Path(__file__).resolve().parent.parent)
        environment["PYTHONPATH"] = package_root + os.pathsep + environment.get("PYTHONPATH", "")
        try:
            with safe_path(self.root, "worker.stderr.log").open("ab") as log:
                process = subprocess.Popen(command, cwd=package_root, env=environment,
                                           stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=log,
                                           creationflags=(getattr(subprocess, "CREATE_NO_WINDOW", 0) |
                                                          getattr(subprocess, "CREATE_NEW_PROCESS_GROUP", 0)))
            with self._locked() as state:
                state["worker"]["launcher_pid"] = process.pid
                state["worker"].pop("launch_error", None)
                self._save(state)
        except OSError:
            with self._locked() as state:
                state["worker"]["launch_error"] = "Worker could not start; tasks remain safely queued. Check the installed core runtime."
                self._save(state)

    def status(self, project=None):
        self.ensure_worker()
        running = self._worker_running()
        project = str(Path(project).resolve()) if project is not None else None
        with self._locked() as state:
            tasks = [self._public(x) for x in state["tasks"] if project is None or x["project"] == project]
            worker = copy.deepcopy(state["worker"])
            worker["running"] = running
            return {"tasks": tasks, "lanes": copy.deepcopy(state["lanes"]), "worker": worker,
                    "model_root": str(self.root)}

    @staticmethod
    def _selected_lanes(lane):
        if lane == "all":
            return LANES
        if lane not in LANES:
            raise WorkflowError("invalid_argument", "lane must be local, cloud or all.")
        return (lane,)

    def pause(self, lane):
        selected = self._selected_lanes(lane)
        with self._locked() as state:
            for name in selected:
                state["lanes"][name]["paused"] = True
            for task in state["tasks"]:
                if task["lane"] not in selected or task["status"] in TERMINAL:
                    continue
                if task["status"] in ("running", "pausing"):
                    if task["kind"] == "openai_images":
                        # The remote request may already be billable. Pause only
                        # future dispatches; let this request finish once.
                        task["progress"]["pause_policy"] = "finish_current_cloud_request"
                    else:
                        task["status"], task["desired_state"] = "pausing", "paused"
                elif task["status"] in ("queued", "waiting_external"):
                    task["status"] = "paused"
                    task.pop("claim", None)
                task["updated_at"] = now()
            self._event(state, "lane_paused", lane=lane)
            self._save(state)
        return self.status()

    def resume(self, lane):
        selected = self._selected_lanes(lane)
        with self._locked() as state:
            for name in selected:
                state["lanes"][name]["paused"] = False
            for task in state["tasks"]:
                if task["lane"] not in selected:
                    continue
                if task["status"] == "paused":
                    task["status"] = "waiting_external" if task["kind"] == "codex_bridge" else "queued"
                    task.pop("desired_state", None)
                elif task["status"] == "pausing":
                    task["desired_state"] = "queued"
                task["updated_at"] = now()
            self._event(state, "lane_resumed", lane=lane)
            self._save(state)
        self.ensure_worker()
        return self.status()

    def cancel(self, task_id):
        with self._locked() as state:
            task = self._find(state, task_id)
            if task["status"] in ("failed", "succeeded"):
                raise WorkflowError("invalid_transition", "A completed task cannot be cancelled.")
            if task["status"] in ("running", "pausing", "cancelling"):
                task["status"], task["desired_state"] = "cancelling", "cancelled"
            else:
                task["status"] = "cancelled"
            task.pop("claim", None)
            task["updated_at"] = now()
            self._event(state, "task_cancelled", task_id=task_id)
            self._save(state)
            result = self._public(task)
        self.ensure_worker()
        return {"task": result}

    def retry(self, task_id):
        with self._locked() as state:
            previous = copy.deepcopy(self._find(state, task_id))
            if previous["status"] not in TERMINAL:
                raise WorkflowError("invalid_transition", "Wait for completion/cancellation or resume a paused task before retrying.")
        snapshot = self._verify_task(previous)
        with self._locked() as state:
            task = self._store_task(snapshot, identifier("group"), previous["parameters"], previous["prompt"],
                                    retry_of=task_id, input_bytes=Path(previous["input_path"]).read_bytes())
            if state["lanes"][task["lane"]]["paused"]:
                task["status"] = "paused"
            state["tasks"].append(task)
            self._event(state, "task_retried", task_id=task["id"], retry_of=task_id)
            self._save(state)
        self.ensure_worker()
        return {"task": self._public(task)}

    def claim(self, task_id):
        with self._locked() as state:
            task = self._find(state, task_id)
            if task["kind"] != "codex_bridge":
                raise WorkflowError("invalid_transition", "Only Codex bridge tasks can be claimed externally.")
            if task["status"] != "waiting_external" or state["lanes"]["cloud"]["paused"]:
                raise WorkflowError("invalid_transition", "This external task is paused, cancelled or already complete.")
            self._verify_task(task)
            token, claim_id = secrets.token_urlsafe(32), identifier("claim")
            expires = (datetime.datetime.now(datetime.timezone.utc) + datetime.timedelta(hours=1)).isoformat()
            if task.get("claim"):
                previous_id = task["claim"]["attempt_id"]
                for attempt in task["attempts"]:
                    if attempt["id"] == previous_id:
                        attempt.update({"status": "superseded", "finished_at": now()})
            task["claim"] = {"token_sha256": digest(token.encode("utf-8")), "scope": task_id,
                             "expires_at": expires, "attempt_id": claim_id}
            task["current_attempt"] = claim_id
            task["attempts"].append({"id": claim_id, "status": "waiting_external", "started_at": now()})
            request_path = safe_path(self.root, "tasks/" + task_id + "/" + claim_id + ".json")
            external = {"schema_version": 1, "operation": "codex_image_generation", "task_id": task_id,
                        "model_root": str(self.root), "claim_token": token, "expires_at": expires,
                        "project": task["project"], "project_id": task["project_id"], "job_id": task["job_id"],
                        "base_version": task["base_version"], "input_path": task["input_path"],
                        "input_sha256": task["input_sha256"], "target_size": task["target_size"],
                        "prompt": task["prompt"], "completion_operation": "generation_complete",
                        "completion_policy": "Import only as a candidate; never composite or adopt automatically."}
            if task.get("reference_images"):
                external.update({"schema_version": 2, "reference_images": copy.deepcopy(task["reference_images"]),
                    "reference_manifest_sha256": task["reference_manifest_sha256"],
                    "ordered_image_paths": [task["input_path"], *[item["image_path"] for item in task["reference_images"]]],
                    "reference_policy": "Supply all ordered image paths as actual image inputs. Image 1 is the target; later images supply only their declared qualities. Do not report image references applied from text-only input."})
            write_new(request_path, _json(external))
            task["request_path"], task["updated_at"] = str(request_path), now()
            self._event(state, "external_claimed", task_id=task_id, attempt_id=claim_id)
            self._save(state)
            return {"task": self._public(task), "claim_token": token, "request_path": str(request_path), "expires_at": expires}

    def _archive_completion(self, task, image, attempt_id, provider_result=None):
        source = Path(image).resolve()
        original_data = source.read_bytes() if source.is_file() else None
        raster = load_image(source)
        target_width, target_height = task["target_size"]
        if abs(raster.width * target_height - raster.height * target_width) > max(target_width, target_height):
            raise WorkflowError("aspect_ratio_mismatch", "Generated image ratio does not match the prepared task. No automatic stretching or cropping was applied.")
        data = source.read_bytes()
        if data != original_data:
            raise WorkflowError("generation_output_changed", "Generated output changed while being archived; finish saving it before completion.")
        original_sha = digest(data)
        directory = safe_path(self.root, "tasks/" + task["id"] + "/results/" + attempt_id)
        directory.mkdir(parents=True, exist_ok=True)
        write_new(directory / (original_sha + ".source"), data)
        canonical = png_bytes(raster)
        canonical_sha = digest(canonical)
        canonical_path = directory / (canonical_sha + ".png")
        write_new(canonical_path, canonical)
        metadata = {}
        for key, value in (provider_result or {}).items():
            if key in ("output_path", "width", "height", "seed", "steps", "elapsed_seconds", "padded_size", "target_size", "model", "response_id", "input_sha256", "geometry", "sha256", "provider_id"):
                metadata[key] = _message(task, value) if isinstance(value, str) else value
        record = {"attempt_id": attempt_id, "image_path": str(canonical_path), "image_sha256": canonical_sha,
                  "original_sha256": original_sha, "original_path": str(directory / (original_sha + ".source")),
                  "width": raster.width, "height": raster.height, "provider_result": metadata, "archived_at": now()}
        write_new(directory / "provenance.json", _json(record))
        return record

    def _finish_import_locked(self, state, task):
        completion = task.get("completion")
        if not completion:
            raise WorkflowError("integrity_error", "An importing task has no durable completion record.")
        self._verify_task(task)
        expected = safe_path(self.root, "tasks/" + task["id"] + "/results/" + completion["attempt_id"] + "/" + completion["image_sha256"] + ".png")
        if str(expected) != completion["image_path"] or not expected.is_file() or file_digest(expected) != completion["image_sha256"]:
            raise WorkflowError("integrity_error", "Archived generated output is missing or modified.")
        project = Project(task["project"])
        public = project.status()
        marker = "generation:" + task["id"] + ":" + completion["image_sha256"]
        existing = [x for x in public["candidates"] if x.get("note") == marker]
        if len(existing) > 1:
            raise WorkflowError("integrity_error", "Duplicate generated candidate provenance was found.")
        if existing:
            candidate = existing[0]
            project._verify_record("candidates", project._find("candidates", candidate["id"]))
            if candidate["job_id"] != task["job_id"] or candidate["base_version"] != task["base_version"]:
                raise WorkflowError("integrity_error", "Recovered candidate does not match this generated task.")
            if file_digest(candidate["image_path"]) != candidate["image"]["sha256"]:
                raise WorkflowError("integrity_error", "Recovered candidate image is modified.")
            stale = public["current_version"] != task["base_version"]
        else:
            imported = project.import_candidate(task["job_id"], expected, note=marker)
            candidate, stale = imported["candidate"], imported["stale"]
        task.update({"status": "succeeded", "candidate_id": candidate["id"], "output_path": completion["image_path"],
                     "output_sha256": completion["image_sha256"], "stale": stale, "updated_at": now(),
                     "finished_at": now(), "progress": {"stage": "succeeded"}})
        task.pop("claim", None)
        task.pop("desired_state", None)
        task.pop("error", None)
        for attempt in task["attempts"]:
            if attempt["id"] == completion["attempt_id"]:
                attempt.update({"status": "succeeded", "finished_at": now(), "output_sha256": completion["image_sha256"]})
        self._event(state, "candidate_imported", task_id=task["id"], candidate_id=candidate["id"], stale=stale)
        self._save(state)
        return {"task": self._public(task), "candidate": candidate, "stale": stale}

    @staticmethod
    def _external_claim(task, task_id, claim_token):
        if not isinstance(claim_token, str) or not claim_token or len(claim_token) > 512:
            raise WorkflowError("invalid_claim", "A scoped claim token is required.")
        if task["kind"] != "codex_bridge":
            raise WorkflowError("invalid_claim", "This task is not an external Codex task.")
        if task["status"] == "succeeded":
            raise WorkflowError("duplicate_completion", "This task already imported its candidate.")
        if task["status"] != "waiting_external":
            raise WorkflowError("invalid_transition", "This task is paused, cancelled or already complete.")
        claim = task.get("claim") or {}
        if (claim.get("scope") != task_id or _age(claim.get("expires_at")) >= 0
                or not secrets.compare_digest(claim.get("token_sha256", ""), digest(claim_token.encode("utf-8")))):
            raise WorkflowError("invalid_claim", "This claim expired or was replaced; claim the current task again.")
        return claim

    def complete(self, task_id, claim_token, image):
        try:
            with self._locked() as state:
                task = self._find(state, task_id)
                claim = self._external_claim(task, task_id, claim_token)
                self._verify_task(task)
                completion = self._archive_completion(task, image, claim["attempt_id"])
                task.update({"completion": completion, "status": "importing", "updated_at": now()})
                self._save(state)
                return self._finish_import_locked(state, task)
        finally:
            self.ensure_worker()

    def fail(self, task_id, claim_token, code, message):
        """Close an external generation failure without importing or retrying."""
        if not isinstance(code, str) or not re.fullmatch(r"[a-z][a-z0-9_]{0,63}", code):
            raise WorkflowError("invalid_argument", "Failure code must contain 1 to 64 lowercase letters, digits or underscores.")
        if not isinstance(message, str) or not message.strip() or len(message) > 2000:
            raise WorkflowError("invalid_argument", "Failure message must contain 1 to 2000 characters.")
        if any(ord(character) < 32 and character not in "\t\r\n" for character in message):
            raise WorkflowError("invalid_argument", "Failure message contains unsupported control characters.")
        with self._locked() as state:
            task = self._find(state, task_id)
            claim = self._external_claim(task, task_id, claim_token)
            safe_message = " ".join(message.split()).replace(claim_token, "[claim redacted]")
            safe_message = re.sub(r"(?i)\bBearer\s+[A-Za-z0-9._~+/-]+=*", "Bearer [redacted]", safe_message)
            safe_message = re.sub(r"\bsk-[A-Za-z0-9_-]{8,}", "[redacted]", safe_message)
            safe_message = re.sub(r"(?i)((?:api[_ -]?key|access[_ -]?token|claim[_ -]?token)[\"']?\s*[:=]\s*[\"']?)[A-Za-z0-9._~+/-]{8,}", r"\1[redacted]", safe_message)
            safe_message = _message(task, safe_message)
            record = {"task_id": task_id, "attempt_id": claim["attempt_id"], "provider_id": task["provider_id"],
                      "project_id": task["project_id"], "job_id": task["job_id"], "base_version": task["base_version"],
                      "code": code, "message": safe_message, "recorded_at": now()}
            path = safe_path(self.root, "tasks/" + task_id + "/results/" + claim["attempt_id"] + "/failure.json")
            if path.exists():
                # Recover an interrupted close after the immutable failure was
                # written but before queue.json committed its terminal state.
                previous = json.loads(path.read_text(encoding="utf-8"))
                if any(previous.get(key) != record[key] for key in ("task_id", "attempt_id", "provider_id", "project_id", "job_id", "base_version", "code", "message")):
                    raise WorkflowError("integrity_error", "An existing external failure record differs from this scoped report.")
                record = previous
            else:
                write_new(path, _json(record))
            self._failed(state, task, WorkflowError(record["code"], record["message"]))
            task["failure_path"] = str(path)
            self._save(state)
            return {"task": self._public(task)}

    def _failed(self, state, task, error):
        task.update({"status": "failed", "updated_at": now(), "finished_at": now(),
                     "error": {"code": getattr(error, "code", "provider_error"), "message": _message(task, error)},
                     "progress": {"stage": "failed"}})
        details = getattr(error, "details", None)
        if isinstance(details, dict):
            task["error"]["details"] = {key: (_message(task, value) if isinstance(value, str) else value)
                                        for key, value in details.items()
                                        if key in ("raw_output_path", "output_size", "target_size")}
        task.pop("claim", None)
        for attempt in task["attempts"]:
            if attempt["id"] == task.get("current_attempt"):
                attempt.update({"status": "failed", "finished_at": now(), "error": task["error"]})
        self._event(state, "task_failed", task_id=task["id"], code=task["error"]["code"])

    def _recover(self, state, worker_id):
        for task in state["tasks"]:
            if task["status"] not in ("running", "pausing", "cancelling"):
                continue
            target = task.get("desired_state")
            if target == "cancelled":
                task["status"] = "cancelled"
            elif task["kind"] == "openai_images":
                # A remote request may have reached the provider before the
                # worker crashed. Never silently submit and bill it again.
                self._failed(state, task, WorkflowError("cloud_request_interrupted", "Worker exited during a cloud request. The remote request may still finish; retry explicitly if another request is wanted."))
            elif target == "paused" or state["lanes"][task["lane"]]["paused"]:
                task["status"] = "paused"
            else:
                task["status"] = "queued"
            for attempt in task["attempts"]:
                if attempt["id"] == task.get("current_attempt"):
                    attempt.update({"status": "interrupted", "finished_at": now(),
                                    "reason": "Previous worker exited; a resumed inference starts from the beginning."})
            task.pop("worker_id", None)
            task.pop("desired_state", None)
            task["updated_at"] = now()
            self._event(state, "interrupted_task_recovered", task_id=task["id"])
        state["worker"] = {"id": worker_id, "pid": os.getpid(), "started_at": now(), "heartbeat": now(), "status": "running"}
        self._save(state)

    def run_worker(self, *, stop_event=None, runner=None, idle_timeout=15, tick=.1):
        """Run until idle; injected runners are for offline tests, never JSON config."""
        stop_event = stop_event or threading.Event()
        runner = runner or _providers().run_provider
        worker_id, active, idle_since = identifier("worker"), {}, None
        startup_deadline = time.monotonic() + 2
        while True:
            try:
                with project_lock(safe_path(self.root, "locks/worker-start")):
                    try:
                        ownership = project_lock(safe_path(self.root, "locks/worker"))
                        ownership.__enter__()
                    except WorkflowError as exc:
                        if exc.code != "project_busy":
                            raise
                        # Probes cannot hold the worker lock while this guard
                        # is ours. A collision therefore is a genuine owner.
                        return {"already_running": True}
                break
            except WorkflowError as exc:
                if exc.code != "project_busy":
                    raise
                if time.monotonic() >= startup_deadline:
                    return {"already_running": True}
                # Only the startup/probe guard is busy. Its bounded retry does
                # not depend on a stale heartbeat left by a terminated worker.
                time.sleep(.01)
        try:
            with self._locked() as state:
                self._recover(state, worker_id)
            last_heartbeat = 0.0
            while not stop_event.is_set():
                with self._locked() as state:
                    changed = False
                    if time.monotonic() - last_heartbeat >= 1:
                        state["worker"]["heartbeat"] = now()
                        last_heartbeat, changed = time.monotonic(), True
                    for lane, running in list(active.items()):
                        task = self._find(state, running["task_id"])
                        if task.get("desired_state") or (lane == "local" and state["lanes"][lane]["paused"]):
                            running["cancel"].set()
                        if running["thread"].is_alive():
                            continue
                        desired = task.pop("desired_state", None)
                        if desired in ("cancelled", "paused", "queued"):
                            task["status"] = desired
                            task["updated_at"] = now()
                            task["progress"] = {"stage": desired, "resume_policy": "restart_inference"}
                            for attempt in task["attempts"]:
                                if attempt["id"] == running["attempt_id"]:
                                    attempt.update({"status": "cancelled" if desired == "cancelled" else "interrupted", "finished_at": now()})
                        elif running["outcome"].get("error"):
                            self._failed(state, task, running["outcome"]["error"])
                        else:
                            try:
                                self._verify_task(task)
                                result = running["outcome"].get("result") or {}
                                output = Path(result.get("output_path", running["output_path"])).resolve()
                                if output != running["output_path"]:
                                    raise WorkflowError("invalid_provider_output", "Provider returned an output outside its owned attempt path.")
                                completion = self._archive_completion(task, output, running["attempt_id"], result)
                                task.update({"completion": completion, "status": "importing", "updated_at": now()})
                                self._save(state)  # Durable intent precedes the project-side import.
                                self._finish_import_locked(state, task)
                            except WorkflowError as exc:
                                if exc.code == "project_busy" and task["status"] == "importing":
                                    task["progress"] = {"stage": "waiting_for_project"}
                                else:
                                    self._failed(state, task, exc)
                            except Exception as exc:
                                self._failed(state, task, exc)
                        task.pop("worker_id", None)
                        del active[lane]
                        changed = True
                    # A crash after importing but before queue save is recovered by
                    # the deterministic generation:<task>:<output-sha> marker.
                    for task in state["tasks"]:
                        if task["status"] == "importing":
                            try:
                                self._finish_import_locked(state, task)
                            except WorkflowError as exc:
                                if exc.code != "project_busy":
                                    self._failed(state, task, exc)
                            changed = True
                    for lane in LANES:
                        if lane in active or state["lanes"][lane]["paused"]:
                            continue
                        task = next((x for x in state["tasks"] if x["lane"] == lane and x["status"] == "queued" and x["kind"] != "codex_bridge"), None)
                        if task is None:
                            continue
                        try:
                            self._verify_task(task)
                            attempt_id = identifier("attempt")
                            directory = safe_path(self.root, "tasks/" + task["id"] + "/attempts/" + attempt_id)
                            directory.mkdir(parents=True)
                            output = directory / "output.png"
                            task.update({"status": "running", "worker_id": worker_id, "current_attempt": attempt_id,
                                         "updated_at": now(), "progress": {"stage": "starting", "resume_policy": "restart_inference"}})
                            task["attempts"].append({"id": attempt_id, "status": "running", "started_at": now(), "output_path": str(output)})
                            self._save(state)
                            cancel, outcome = threading.Event(), {}
                            snapshot = copy.deepcopy(task)

                            def invoke(owned=snapshot, path=output, event=cancel, answer=outcome):
                                last_progress = [0.0]

                                def progress(value):
                                    if time.monotonic() - last_progress[0] < .2:
                                        return
                                    last_progress[0] = time.monotonic()
                                    try:
                                        with self._locked() as current:
                                            item = self._find(current, owned["id"])
                                            if item.get("current_attempt") != owned["current_attempt"]:
                                                return
                                            sanitized = {}
                                            for key in ("stage", "message", "step", "steps", "fraction", "percent", "elapsed_seconds"):
                                                if key in value and isinstance(value[key], (str, int, float, bool)) and not (isinstance(value[key], float) and not math.isfinite(value[key])):
                                                    sanitized[key] = _message(owned, value[key]) if isinstance(value[key], str) else value[key]
                                            if "fraction" not in sanitized and isinstance(value.get("progress"), (int, float)) and math.isfinite(value["progress"]) and 0 <= value["progress"] <= 1:
                                                sanitized["fraction"] = value["progress"]
                                                sanitized["percent"] = value["progress"] * 100
                                            item["progress"], item["updated_at"] = sanitized, now()
                                            self._save(current)
                                    except WorkflowError:
                                        pass  # A transient UI operation must not fail inference.

                                try:
                                    answer["result"] = runner(owned["parameters"], owned, path, event, progress)
                                except Exception as exc:
                                    answer["error"] = exc

                            thread = threading.Thread(target=invoke, name="natural-shaping-" + lane, daemon=True)
                            active[lane] = {"task_id": task["id"], "attempt_id": attempt_id, "cancel": cancel,
                                            "thread": thread, "outcome": outcome, "output_path": output}
                            thread.start()
                            changed = True
                        except Exception as exc:
                            self._failed(state, task, exc)
                            changed = True
                    if changed:
                        self._save(state)
                    pending = active or any(x["status"] in ("queued", "importing") and not state["lanes"][x["lane"]]["paused"] for x in state["tasks"])
                if pending:
                    idle_since = None
                elif idle_since is None:
                    idle_since = time.monotonic()
                elif time.monotonic() - idle_since >= idle_timeout:
                    break
                stop_event.wait(tick)
        finally:
            for running in active.values():
                running["cancel"].set()
            for running in active.values():
                running["thread"].join(timeout=10)
            with self._locked() as state:
                for running in active.values():
                    task = self._find(state, running["task_id"])
                    target = task.get("desired_state")
                    if target == "cancelled":
                        task["status"] = "cancelled"
                    elif task["kind"] == "openai_images":
                        self._failed(state, task, WorkflowError("cloud_request_interrupted", "Worker stopped during a cloud request. Retry explicitly; the original remote request may still finish."))
                    else:
                        task["status"] = "paused" if state["lanes"][task["lane"]]["paused"] else "queued"
                    task.pop("worker_id", None)
                    task.pop("desired_state", None)
                    for attempt in task["attempts"]:
                        if attempt["id"] == running["attempt_id"]:
                            attempt.update({"status": "interrupted", "finished_at": now(), "reason": "Worker stopped; inference will restart from the beginning."})
                state["worker"].update({"status": "stopped", "heartbeat": now(), "stopped_at": now()})
                self._save(state)
            ownership.__exit__(*sys.exc_info())
        return {"already_running": False, "worker_id": worker_id}


def worker_main(arguments):
    parser = argparse.ArgumentParser(description="Natural Shaping durable generation worker")
    parser.add_argument("--model-root", required=True)
    values = parser.parse_args(arguments)
    GenerationQueue(values.model_root, auto_start=False).run_worker()
    return 0


def dispatch(request):
    request = dict(request)
    op = request.pop("op", None)
    model_root = request.pop("model_root", None)
    queue = GenerationQueue(model_root)
    names = {"model_config_get": "config_get", "model_config_save": "config_save", "model_probe": "probe",
             "generation_enqueue": "enqueue", "generation_status": "status", "generation_pause": "pause",
             "generation_resume": "resume", "generation_cancel": "cancel", "generation_retry": "retry",
             "generation_claim": "claim", "generation_complete": "complete", "generation_fail": "fail"}
    if op not in names:
        raise WorkflowError("unknown_operation", "Unknown model queue operation.")
    method = getattr(queue, names[op])
    try:
        inspect.signature(method).bind(**request)
    except TypeError as exc:
        raise WorkflowError("invalid_argument", str(exc))
    return method(**request)

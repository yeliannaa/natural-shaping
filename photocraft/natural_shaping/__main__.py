"""One JSON request per process; stdout contains exactly one JSON response."""

import contextlib
import inspect
import json
from pathlib import Path
import sys
import threading

from . import Project, __version__
from .errors import WorkflowError


OPERATIONS = {"status", "checkpoint", "prepare_patch", "import_candidate", "inspect_candidate_crop", "import_cropped_candidate", "composite", "adopt",
              "review", "risk", "plan", "confirm_plan", "export", "preview", "verify", "version_snapshot"}


@contextlib.contextmanager
def _watch_cancellation(cancel_file):
    """Translate a UI-owned sentinel into the adapter's cooperative Event."""
    if cancel_file is None:
        yield None
        return
    if not isinstance(cancel_file, str) or not cancel_file.strip():
        raise WorkflowError("invalid_argument", "_cancel_file must be a non-empty local sentinel path.")
    sentinel = Path(cancel_file).resolve()
    cancelled, stop = threading.Event(), threading.Event()

    def watch():
        while not stop.is_set():
            if sentinel.exists():
                cancelled.set()
                return
            stop.wait(.1)

    if sentinel.exists():
        cancelled.set()
    worker = threading.Thread(target=watch, name="natural-shaping-cancellation", daemon=True)
    worker.start()
    try:
        yield cancelled
    finally:
        stop.set()
        worker.join(timeout=1)


def dispatch(request):
    if not isinstance(request, dict):
        raise WorkflowError("invalid_request", "The request must be a JSON object.")
    request = dict(request)
    op = request.pop("op", None)
    from .edge_return import OP as EDGE_RETURN_OP, edge_return_export
    from .edge_workflow import (
        PREPARE as EDGE_PREPARE, READ as EDGE_READ, RENDER as EDGE_RENDER, ACCEPT as EDGE_ACCEPT,
        edge_workflow_prepare, edge_workflow_read, edge_workflow_render, edge_workflow_accept_preview,
    )
    from .photo_workflow import (
        PREPARE as PHOTO_PREPARE, READ as PHOTO_READ, RENDER as PHOTO_RENDER, ACCEPT as PHOTO_ACCEPT,
        photo_workflow_prepare, photo_workflow_read, photo_workflow_render, photo_workflow_accept_preview,
    )
    from .one_click import (
        PREVIEW as ONE_CLICK_PREVIEW, REFINE as ONE_CLICK_REFINE, RECENT as ONE_CLICK_RECENT, EXPORT as ONE_CLICK_EXPORT,
        one_click_preview, one_click_refine, one_click_recent, one_click_export,
    )
    from .highp import highp_prepare, highp_preview, highp_export
    from .pixel_review import review_difference
    from .project_archive import project_pack, project_storage_report, project_unpack
    from .raw_adapter import raw_capabilities, raw_prepare
    from .series import series_match
    from .face_warp import face_liquify_preview
    from .frame_check import quality_frame_check
    file_workflows = {
        "quality_frame_check": quality_frame_check,
        "face_liquify_preview": face_liquify_preview,
        "series_match": series_match,
        "raw_prepare": raw_prepare, "raw_capabilities": raw_capabilities,
        "project_pack": project_pack, "project_storage_report": project_storage_report,
        "project_unpack": project_unpack,
        "highp_prepare": highp_prepare, "highp_preview": highp_preview, "highp_export": highp_export,
        "review_difference": review_difference,
        EDGE_RETURN_OP: edge_return_export, EDGE_PREPARE: edge_workflow_prepare,
        EDGE_READ: edge_workflow_read, EDGE_RENDER: edge_workflow_render, EDGE_ACCEPT: edge_workflow_accept_preview,
        PHOTO_PREPARE: photo_workflow_prepare, PHOTO_READ: photo_workflow_read,
        PHOTO_RENDER: photo_workflow_render, PHOTO_ACCEPT: photo_workflow_accept_preview,
        ONE_CLICK_PREVIEW: one_click_preview, ONE_CLICK_REFINE: one_click_refine,
        ONE_CLICK_RECENT: one_click_recent, ONE_CLICK_EXPORT: one_click_export,
    }
    if isinstance(op, str) and op in file_workflows:
        handler = file_workflows[op]
        cancellable = op in (ONE_CLICK_PREVIEW, ONE_CLICK_REFINE)
        cancel_file = request.pop("_cancel_file", None) if cancellable else None
        if cancellable and "cancel" in request:
            raise WorkflowError("invalid_argument", "Use the cancellation sentinel.")
        try:
            inspect.signature(handler).bind(**request)
        except TypeError as exc:
            raise WorkflowError("invalid_argument", str(exc)) from exc
        if cancellable:
            with _watch_cancellation(cancel_file) as cancel:
                return handler(**request, cancel=cancel)
        return handler(**request)
    from .generation import OPERATIONS as GENERATION_OPERATIONS
    from .quality import OPERATIONS as QUALITY_OPERATIONS
    from .retouch import OPERATIONS as RETOUCH_OPERATIONS
    from .inspection import OPERATIONS as INSPECTION_OPERATIONS
    from .geometry import OPERATIONS as GEOMETRY_OPERATIONS
    from .render_stack import OPERATIONS as RENDER_STACK_OPERATIONS
    from .treatment import OPERATIONS as TREATMENT_OPERATIONS
    from .execution import OPERATIONS as EXECUTION_OPERATIONS
    from .visual_review import OPERATIONS as VISUAL_REVIEW_OPERATIONS
    from .lighting import OPERATIONS as LIGHTING_OPERATIONS
    from .registration import OPERATIONS as REGISTRATION_OPERATIONS
    from .repair_strategy import OPERATIONS as REPAIR_STRATEGY_OPERATIONS
    from .region_assist import OPERATIONS as REGION_ASSIST_OPERATIONS
    from .linked_geometry import OPERATIONS as LINKED_GEOMETRY_OPERATIONS
    from .finishing import OPERATIONS as FINISHING_OPERATIONS
    from .prop_completion import OPERATIONS as PROP_COMPLETION_OPERATIONS
    from .interactive_preview import OPERATIONS as INTERACTIVE_PREVIEW_OPERATIONS
    from .shaping_assist import OPERATIONS as SHAPING_ASSIST_OPERATIONS
    from .connection_finish import OPERATIONS as CONNECTION_FINISH_OPERATIONS
    from .selective_color import OPERATIONS as SELECTIVE_COLOR_OPERATIONS
    from .shaping_variants import OPERATIONS as SHAPING_VARIANTS_OPERATIONS
    from .mask_refinement import OPERATIONS as MASK_REFINEMENT_OPERATIONS
    from .mask_draft_copy import (OPERATIONS as VECTOR_DRAFT_OPERATIONS,
                                  MAX_SOURCE_PIXELS as VECTOR_DRAFT_MAX_PIXELS,
                                  MAX_MASK_BYTES as VECTOR_DRAFT_MAX_MASK_BYTES,
                                  MAX_PREVIEW_EDGE as VECTOR_DRAFT_MAX_PREVIEW_EDGE,
                                  MAX_INLINE_BASE64 as VECTOR_DRAFT_MAX_INLINE_BASE64,
                                  MAX_DRAFT_MARKS as VECTOR_DRAFT_MAX_MARKS,
                                  MAX_DRAFT_POINTS as VECTOR_DRAFT_MAX_POINTS,
                                  MAX_DRAFT_BYTES as VECTOR_DRAFT_MAX_DRAFT_BYTES,
                                  MAX_MASK_LINEAGE as VECTOR_DRAFT_MAX_MASK_LINEAGE,
                                  SMALL_SOURCE_PIXELS as VECTOR_DRAFT_SMALL_PIXELS)
    from .mixed_material_preflight import OPERATIONS as MIXED_MATERIAL_PREFLIGHT_OPERATIONS
    from .tone_presets import OPERATIONS as TONE_PRESET_OPERATIONS
    from .workflow_presets import OPERATIONS as WORKFLOW_PRESET_OPERATIONS
    from .lighting_presets import OPERATIONS as LIGHTING_TEMPLATE_OPERATIONS
    if op in LIGHTING_TEMPLATE_OPERATIONS:
        from .lighting_presets import dispatch as dispatch_lighting_templates
        return dispatch_lighting_templates({"op": op, **request})
    if op in WORKFLOW_PRESET_OPERATIONS:
        from .workflow_presets import dispatch as dispatch_workflow_presets
        return dispatch_workflow_presets({"op": op, **request})
    if op in TONE_PRESET_OPERATIONS:
        from .tone_presets import dispatch as dispatch_tone_presets
        return dispatch_tone_presets({"op": op, **request})
    if op in MIXED_MATERIAL_PREFLIGHT_OPERATIONS:
        from .mixed_material_preflight import dispatch as dispatch_mixed_material_preflight
        return dispatch_mixed_material_preflight({"op": op, **request})
    if op in VECTOR_DRAFT_OPERATIONS:
        from .mask_draft_copy import dispatch as dispatch_vector_draft
        return dispatch_vector_draft({"op": op, **request})
    if op in MASK_REFINEMENT_OPERATIONS:
        from .mask_refinement import dispatch as dispatch_mask_refinement
        return dispatch_mask_refinement({"op": op, **request})
    if op in SHAPING_VARIANTS_OPERATIONS:
        from .shaping_variants import dispatch as dispatch_shaping_variants
        return dispatch_shaping_variants({"op": op, **request})
    if op in SELECTIVE_COLOR_OPERATIONS:
        from .selective_color import dispatch as dispatch_selective_color
        return dispatch_selective_color({"op": op, **request})
    if op in SHAPING_ASSIST_OPERATIONS:
        from .shaping_assist import dispatch as dispatch_shaping_assist
        return dispatch_shaping_assist({"op": op, **request})
    if op in CONNECTION_FINISH_OPERATIONS:
        from .connection_finish import dispatch as dispatch_connection_finish
        return dispatch_connection_finish({"op": op, **request})
    if op in GENERATION_OPERATIONS:
        from .generation import dispatch as dispatch_generation
        return dispatch_generation({"op": op, **request})
    if op in QUALITY_OPERATIONS:
        from .quality import dispatch as dispatch_quality
        return dispatch_quality({"op": op, **request})
    if op in RETOUCH_OPERATIONS:
        from .retouch import dispatch as dispatch_retouch
        return dispatch_retouch({"op": op, **request})
    if op in INSPECTION_OPERATIONS:
        from .inspection import dispatch as dispatch_inspection
        return dispatch_inspection({"op": op, **request})
    if op in GEOMETRY_OPERATIONS:
        from .geometry import dispatch as dispatch_geometry
        return dispatch_geometry({"op": op, **request})
    if op in RENDER_STACK_OPERATIONS:
        from .render_stack import dispatch as dispatch_render_stack
        return dispatch_render_stack({"op": op, **request})
    if op in TREATMENT_OPERATIONS:
        from .treatment import dispatch as dispatch_treatment
        return dispatch_treatment({"op": op, **request})
    if op in EXECUTION_OPERATIONS:
        from .execution import dispatch as dispatch_execution
        return dispatch_execution({"op": op, **request})
    if op in VISUAL_REVIEW_OPERATIONS:
        from .visual_review import dispatch as dispatch_visual_review
        return dispatch_visual_review({"op": op, **request})
    if op in LIGHTING_OPERATIONS:
        from .lighting import dispatch as dispatch_lighting
        return dispatch_lighting({"op": op, **request})
    if op in REGISTRATION_OPERATIONS:
        from .registration import dispatch as dispatch_registration
        return dispatch_registration({"op": op, **request})
    if op in REPAIR_STRATEGY_OPERATIONS:
        from .repair_strategy import dispatch as dispatch_repair_strategy
        return dispatch_repair_strategy({"op": op, **request})
    if op in REGION_ASSIST_OPERATIONS:
        from .region_assist import dispatch as dispatch_region_assist
        return dispatch_region_assist({"op": op, **request})
    if op in LINKED_GEOMETRY_OPERATIONS:
        from .linked_geometry import dispatch as dispatch_linked_geometry
        return dispatch_linked_geometry({"op": op, **request})
    if op in FINISHING_OPERATIONS:
        from .finishing import dispatch as dispatch_finishing
        return dispatch_finishing({"op": op, **request})
    if op in PROP_COMPLETION_OPERATIONS:
        from .prop_completion import dispatch as dispatch_prop
        return dispatch_prop({"op": op, **request})
    if op in INTERACTIVE_PREVIEW_OPERATIONS:
        from .interactive_preview import dispatch as dispatch_interactive_preview
        return dispatch_interactive_preview({"op": op, **request})
    if op == "capabilities":
        return {"version": __version__, "schema_version": 1, "operations": sorted(OPERATIONS | GENERATION_OPERATIONS | QUALITY_OPERATIONS | RETOUCH_OPERATIONS | INSPECTION_OPERATIONS | GEOMETRY_OPERATIONS | RENDER_STACK_OPERATIONS | TREATMENT_OPERATIONS | EXECUTION_OPERATIONS | VISUAL_REVIEW_OPERATIONS | LIGHTING_OPERATIONS | REGISTRATION_OPERATIONS | REPAIR_STRATEGY_OPERATIONS | REGION_ASSIST_OPERATIONS | LINKED_GEOMETRY_OPERATIONS | FINISHING_OPERATIONS | PROP_COMPLETION_OPERATIONS | INTERACTIVE_PREVIEW_OPERATIONS | SHAPING_ASSIST_OPERATIONS | CONNECTION_FINISH_OPERATIONS | SELECTIVE_COLOR_OPERATIONS | SHAPING_VARIANTS_OPERATIONS | MASK_REFINEMENT_OPERATIONS | VECTOR_DRAFT_OPERATIONS | MIXED_MATERIAL_PREFLIGHT_OPERATIONS | TONE_PRESET_OPERATIONS | WORKFLOW_PRESET_OPERATIONS | LIGHTING_TEMPLATE_OPERATIONS | set(file_workflows) | {"create", "open", "export_psd"}),
                "image_modes": ["RGB8", "RGBA8"], "max_pixels": 100000000,
                "generation_models_called": False, "generation_available": True, "editor_required": False,
                "optional_adapter_operations": ["export_psd", "raw_prepare"],
                "raw_input_probe": "raw_capabilities",
                "quality_workflow_available": True, "quality_coordinate_space": "native_master_pixels",
                "retouch_available": True, "inspection_available": True,
                "inspection_semantic_detection": False, "geometry_available": True,
                "geometry_automatic_landmarks": False, "stable_geometry_render_available": True,
                "treatment_available": True, "treatment_automatic_aesthetic_scoring": False,
                "treatment_prepare_identity_guard": {"schema_version": 1, "operation": "treatment_prepare",
                    "fields": ["expected_version", "expected_project_id", "expected_source_sha256"],
                    "same_project_lock": True, "before_persistent_writes": True,
                    "all_fields_required_for_guarantee": True, "optional_for_legacy_requests": True},
                "execution_available": True, "conditional_task_recipes_available": True,
                "visual_review_bridge_available": True, "visual_review_embedded_model": False,
                "linked_lighting_available": True, "anchor_registration_available": True,
                "registration_automatic_landmarks": False, "composite_preflight_available": True,
                "cause_driven_repair_available": True, "repair_automatic_success": False,
                "material_soft_protection_available": True,
                "region_assist_available": True, "region_assist_embedded_semantic_model": False,
                "aesthetic_reference_pixels_available": True,
                "linked_geometry_available": True,
                "mixed_material_preflight": {"operation": "mixed_material_preflight",
                    "context_operation": "mixed_material_preflight_context", "advisory_only": True,
                    "enforced_on_preview": False, "continuous_upper_bound_certified": False,
                    "max_source_pixels": 16000000, "max_rect_side": 1024, "max_samples": 100000,
                    "max_field_terms": 1200000, "sampling_budget_scope": "grid_samples_only",
                    "freeze_boundary_scan_budgeted": False, "total_cpu_time_hard_limit": False,
                    "process_tree_memory_hard_limit": False, "lock_file_may_be_created_or_initialized": True},
                "native_finishing_available": True, "derived_resize_available": True,
                "prop_completion_available": True, "disposable_fast_preview_available": True,
                "prop_local_donor_geometry_available": True, "prop_limited_context_available": True,
                "object_structure_references_available": True,
                "shaping_suggestions_available": True, "shaping_embedded_landmark_model": False,
                "native_mask_edge_refinement_available": True,
                "raster_refinement_preview": {"schema_version": 1, "experimental_backend_only": True,
                    "operation": "quality_mask_refine_preview", "guarded_operation": "quality_mask_refine_preview_guarded",
                    "max_source_pixels": 16000000, "max_preview_edge": 1024,
                    "guarded_required_above_pixels": 8000000,
                    "preview_is_confirmation": False, "final_effective_mask": False,
                    "save_requires_matching_preview": False, "user_protection_layer_recoverable": False,
                    "project_records_modified": False, "resource_reservation": False},
                "user_protection_erase": {"schema_version": 1, "explicit_opt_in": True,
                    "mandatory_protection_reapplied": True, "parent_mask_immutable": True,
                    "same_request_target_add_forbidden": True, "save_idempotent": True,
                    # Existing onedir packaging has separately mutable runtime files.
                    # The UI must not treat an exe-only digest as a runtime binding.
                    "ui_runtime_binding_validated": False,
                    "operations": ["quality_mask_refine", "quality_mask_refine_guarded"]},
                "vector_mask_draft_copy": {"protocol_version": 4, "experimental_backend_only": True,
                    "copy_operation": "quality_vector_draft_copy", "save_operation": "quality_vector_draft_save",
                    "guarded_copy_operation": "quality_vector_draft_copy_guarded",
                    "guarded_save_operation": "quality_vector_draft_save_guarded",
                    "preview_operation": "quality_vector_draft_preview",
                    "guarded_preview_operation": "quality_vector_draft_preview_guarded",
                    "preview_available": True, "mandatory_protection_preview_available": True,
                    "preview_is_confirmation": False, "save_requires_matching_preview": False,
                    "supported_base_masks": ["empty", "default"], "requires_confirmed_treatment": True,
                    "copied_children_can_be_recopied": True, "max_mask_lineage": VECTOR_DRAFT_MAX_MASK_LINEAGE, "save_idempotent": False,
                    "any_save_error_or_missing_response_requires_inspection": True,
                    "guarded_save_cleanup_error": "mask_save_commit_unknown",
                    "preview_small_source_pixels": VECTOR_DRAFT_SMALL_PIXELS,
                    "max_source_pixels": VECTOR_DRAFT_MAX_PIXELS, "max_mask_bytes": VECTOR_DRAFT_MAX_MASK_BYTES,
                    "max_preview_edge": VECTOR_DRAFT_MAX_PREVIEW_EDGE, "max_inline_base64": VECTOR_DRAFT_MAX_INLINE_BASE64,
                    "max_draft_marks": VECTOR_DRAFT_MAX_MARKS, "max_draft_points": VECTOR_DRAFT_MAX_POINTS,
                    "max_draft_bytes": VECTOR_DRAFT_MAX_DRAFT_BYTES,
                    "all_operations_above_small_source_require_guarded_operation": True,
                    "guarded_operations_windows_only_above_threshold": True,
                    "preview_decodes_full_frame_masks": True, "preview_may_full_decode_source": True,
                    "resource_reservation": False},
                "experimental_large_refinement_admission": {"operation": "quality_mask_refine_guarded",
                    "source_pixels_threshold": 8000000, "max_source_pixels": 64000000,
                    "windows_only_above_threshold": True,
                    "mutex_scope": "same_windows_session_opt_in_callers_only",
                    "resource_reservation": False, "process_tree_memory_limit": False},
                "connection_tone_finishing_available": True, "connection_geometry_reconstruction": False}
    path = request.pop("project", None)
    if not isinstance(path, str) or not path:
        raise WorkflowError("invalid_request", "Supply an absolute or relative project directory in 'project'.")
    try:
        if op == "create":
            inspect.signature(Project.create).bind(path, **request)
            return Project.create(path, **request).status()
        project = Project(path)
        if op == "export_psd":
            from adapters.photocraft import AdapterCancelled, AdapterError, AdapterTimeout, export_project
            cancel_file = request.pop("_cancel_file", None)
            if "cancel_event" in request:
                raise WorkflowError("invalid_argument", "Use _cancel_file for cooperative cancellation; cancel_event is an internal adapter argument.")
            inspect.signature(export_project).bind(project, **request)
            try:
                with _watch_cancellation(cancel_file) as cancel_event:
                    return export_project(project, **request, cancel_event=cancel_event)
            except AdapterTimeout as exc:
                raise WorkflowError("editor_timeout", str(exc))
            except AdapterCancelled as exc:
                raise WorkflowError("editor_cancelled", str(exc))
            except AdapterError as exc:
                raise WorkflowError("editor_export_failed", str(exc))
        if op == "open":
            op = "status"
        if op not in OPERATIONS:
            raise WorkflowError("unknown_operation", "Unknown operation: " + str(op))
        method = getattr(project, op)
        inspect.signature(method).bind(**request)
        return method(**request)
    except TypeError as exc:
        raise WorkflowError("invalid_argument", str(exc))


def main():
    if hasattr(sys.stdin, "reconfigure"):
        sys.stdin.reconfigure(encoding="utf-8")
        sys.stdout.reconfigure(encoding="utf-8")
        sys.stderr.reconfigure(encoding="utf-8")
    if len(sys.argv) > 1 and sys.argv[1] == "worker":
        from .generation import worker_main
        return worker_main(sys.argv[2:])
    if len(sys.argv) > 1 and sys.argv[1] == "photocraft-bundle":
        from .photocraft_bundle import main as bundle_main
        return bundle_main(sys.argv[2:])
    if len(sys.argv) > 1 and sys.argv[1] == "image-handoff":
        from .image_handoff import main as handoff_main
        return handoff_main(sys.argv[2:])
    if len(sys.argv) != 2 or sys.argv[1] != "request":
        sys.stdout.write(json.dumps({"ok": False, "error": {"code": "usage", "message": "Use python -m natural_shaping request and send one JSON request on stdin."}}) + "\n")
        return 2
    try:
        raw = sys.stdin.read(1024 * 1024 + 1)
        if len(raw) > 1024 * 1024:
            raise WorkflowError("invalid_request", "Request JSON exceeds 1 MiB.")
        try:
            request = json.loads(raw)
        except ValueError as exc:
            raise WorkflowError("invalid_request", "Invalid JSON: " + str(exc))
        response = {"ok": True, "result": dispatch(request)}
    except WorkflowError as exc:
        response = {"ok": False, "error": {"code": exc.code, "message": exc.message}}
    except Exception as exc:
        # Never emit tracebacks, environment variables or credentials into the UI.
        response = {"ok": False, "error": {"code": "internal_error", "message": str(exc)}}
    sys.stdout.write(json.dumps(response, ensure_ascii=False, allow_nan=False) + "\n")
    return 0 if response["ok"] else 1


if __name__ == "__main__":
    raise SystemExit(main())

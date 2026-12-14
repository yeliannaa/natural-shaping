"""Disposable cache integrity, source fencing and true out-of-order completion."""

from concurrent.futures import ThreadPoolExecutor
import copy
import json
from pathlib import Path
import tempfile
import threading
import types
import unittest
from unittest.mock import patch

from PIL import Image, ImageCms

from natural_shaping import Project, WorkflowError
from natural_shaping.finishing import Finishing
from natural_shaping.images import load_image
from natural_shaping.interactive_preview import InteractivePreview, dispatch
from natural_shaping.quality import Quality
from natural_shaping.retouch import Retouch
from natural_shaping.storage import file_digest


class InteractivePreviewTests(unittest.TestCase):
    def setUp(self):
        temporary_root = Path(__file__).resolve().parent / ".tmp"
        temporary_root.mkdir(exist_ok=True)
        self.temp = tempfile.TemporaryDirectory(prefix="fast-preview-", dir=temporary_root)
        self.root = Path(self.temp.name)
        self.source = self.root/"source.png"
        im = Image.new("RGBA", (160, 128))
        for y in range(im.height):
            for x in range(im.width):
                im.putpixel((x,y), (30+x//2, 50+y//2, 50+(x*7+y*11)%101, 255))
        self.profile = ImageCms.ImageCmsProfile(ImageCms.createProfile("sRGB")).tobytes()
        im.save(self.source,icc_profile=self.profile)
        self.project = Project.create(self.root/"project",self.source)
        self.base = self.project.status()["current_version"]
        plan = self.project.plan("Disposable visual tuning only",[{"id":"whole","label":"Whole native finishing"}])["plan"]
        self.project.confirm_plan(plan["id"])
        self.preview = InteractivePreview(self.project)

    def tearDown(self):
        self.temp.cleanup()

    def run_preview(self,revision=1,session="tone",parameters=None,kind="tone",**kwargs):
        return self.preview.fast_preview(kwargs.pop("expected_version",self.base),kind,
                    {"adjustments":{"exposure":.3}} if parameters is None else parameters,
                    revision,session,kwargs.pop("max_edge",96),**kwargs)

    def assert_code(self,code,function,*args,**kwargs):
        with self.assertRaises(WorkflowError) as error:
            function(*args,**kwargs)
        self.assertEqual(error.exception.code,code)

    def image(self,result):
        return load_image(result["preview_path"])

    def mask(self,rect):
        job = self.project.prepare_patch([0,0,160,128],self.base)["job"]
        return Quality(self.project).region_mask(job["id"],self.base,
                regions=[{"mode":"protect","shape":"rect","rect":rect}])["mask"]

    def test_disposable_actual_tone_and_zero_manifest_mutation(self):
        manifest = self.project.manifest_path.read_bytes()
        source_sha = file_digest(self.source)
        result = self.run_preview()
        self.assertEqual(result["status"],"ready")
        self.assertTrue(result["disposable"])
        self.assertTrue(result["approximate"])
        self.assertFalse(result["reviewable"])
        self.assertFalse(result["adoptable"])
        self.assertFalse(result["models_loaded"])
        self.assertEqual(self.image(result).size,(96,77))
        self.assertEqual(self.image(result).info["icc_profile"],self.profile)
        self.assertGreater(self.image(result).getpixel((40,40))[0],50)
        self.assertEqual(self.project.manifest_path.read_bytes(),manifest)
        self.assertEqual(file_digest(self.source),source_sha)

    def test_identical_pixels_hot_cache_and_separate_revision(self):
        first = self.run_preview()
        second = self.run_preview(revision=2)
        self.assertFalse(first["cache_hit"])
        self.assertTrue(second["cache_hit"])
        self.assertEqual(second["timing"]["compute_ms"],0)
        self.assertEqual(first["cache_key"],second["cache_key"])
        self.assertEqual(self.image(first).tobytes(),self.image(second).tobytes())

    def test_source_reference_is_same_crop_and_survives_hot_cache_and_status(self):
        params={"adjustments":{"exposure":.3},"crop_rect":[20,20,40,40]}
        first=self.run_preview(parameters=params)
        ref=Path(first["source_preview_path"])
        self.assertEqual(file_digest(ref),first["source_preview_sha256"])
        self.assertEqual(ref.stem,first["source_preview_key"])
        source=load_image(ref)
        self.assertEqual(source.size,(40,40))
        self.assertEqual(source.tobytes(),load_image(self.source).crop((20,20,60,60)).tobytes())
        self.assertEqual(source.info["icc_profile"],self.profile)
        hot=self.run_preview(2,parameters=params)
        self.assertTrue(hot["cache_hit"])
        self.assertEqual(hot["source_preview_sha256"],first["source_preview_sha256"])
        status=self.preview.fast_preview_status("tone",self.base,2)
        self.assertEqual(status["source_preview_sha256"],first["source_preview_sha256"])
        self.assertIsNone(self.preview.fast_preview_status("tone",self.base,1)["source_preview_path"])
        changed=self.run_preview(3,parameters={"adjustments":{"exposure":.3},"crop_rect":[21,20,40,40]})
        self.assertNotEqual(changed["source_preview_key"],first["source_preview_key"])

    def test_missing_or_corrupt_source_reference_does_not_lose_output(self):
        first=self.run_preview()
        ref=Path(first["source_preview_path"])
        ref.write_bytes(b"corrupt")
        status=self.preview.fast_preview_status("tone",self.base,1)
        self.assertEqual(status["status"],"ready")
        self.assertTrue(status["displayable"])
        self.assertIsNone(status["source_preview_path"])
        self.assertIsNone(status["source_preview_sha256"])
        hot=self.run_preview(2)
        self.assertFalse(hot["cache_hit"])
        self.assertTrue(hot["displayable"])
        self.assertEqual(hot["source_preview_sha256"],first["source_preview_sha256"])
        self.assertEqual(hot["preview_sha256"],first["preview_sha256"])
        self.assertEqual(file_digest(Path(hot["source_preview_path"])),hot["source_preview_sha256"])
        self.assertIsNone(self.preview.fast_preview_status("tone",self.base,1)["source_preview_path"])
        Path(hot["source_preview_path"]).unlink()
        missing=self.preview.fast_preview_status("tone",self.base,2)
        self.assertTrue(missing["displayable"])
        self.assertIsNone(missing["source_preview_path"])
        rebuilt=self.run_preview(2)
        self.assertEqual(rebuilt["source_preview_sha256"],first["source_preview_sha256"])
        self.assertTrue(Path(rebuilt["source_preview_path"]).is_file())

    def test_output_sizes_and_distinct_native_crops_are_in_cache_key(self):
        first=self.run_preview()
        bigger=self.run_preview(2,max_edge=128)
        crop=self.run_preview(3,parameters={"adjustments":{"exposure":.3},"crop_rect":[20,20,60,70]})
        self.assertEqual(len({first["cache_key"],bigger["cache_key"],crop["cache_key"]}),3)
        self.assertEqual(self.image(crop).size,(60,70))

    def test_different_source_version_same_pixel_canvas_has_distinct_key(self):
        first=self.run_preview()
        version=self.project.checkpoint(self.source,self.base)["version"]
        self.project.adopt(version["id"],self.base)
        second=self.run_preview(2,expected_version=version["id"])
        self.assertNotEqual(first["cache_key"],second["cache_key"])

    def test_backend_algorithm_version_in_key(self):
        first=self.run_preview()
        with patch("natural_shaping.interactive_preview.ALGORITHM","new-algorithm"):
            second=self.run_preview(2)
        self.assertNotEqual(first["cache_key"],second["cache_key"])

    def test_frozen_code_without_source_files_still_invalidates_same_version_rebuild(self):
        from natural_shaping import interactive_preview as module
        with patch.object(module,"_source_digest",return_value=None):
            before=module._algorithm_fingerprint()
            with patch.dict(module._FROZEN_MODULE_FINGERPRINTS,{"natural_shaping.finishing":"f"*64}):
                after=module._algorithm_fingerprint()
        self.assertNotEqual(before,after)

    def test_frozen_fingerprint_includes_constants_and_nested_code(self):
        from natural_shaping import interactive_preview as module
        fixture=types.ModuleType("frozen_fixture")
        exec("def pixel():\n return lambda value: value+3",fixture.__dict__)
        before=module._module_code_digest(fixture)
        exec("def pixel():\n return lambda value: value+4",fixture.__dict__)
        after=module._module_code_digest(fixture)
        self.assertNotEqual(before,after)

    def test_same_revision_changed_parameters_refused_and_lower_revision_hidden(self):
        self.run_preview(3)
        self.assert_code("preview_revision_conflict",self.run_preview,3,parameters={"adjustments":{"exposure":.2}})
        result=self.run_preview(2)
        self.assertEqual(result["status"],"superseded")
        self.assertIsNone(result["preview_path"])
        self.assertFalse(result["displayable"])

    def test_out_of_order_compute_newer_revision_wins_and_old_never_published(self):
        from natural_shaping import interactive_preview as module
        entered,release=threading.Event(),threading.Event()
        original=module._compute
        def slow(snapshot):
            if snapshot["parameters"]["adjustments"]["exposure"]==.1:
                entered.set()
                if not release.wait(10):raise AssertionError("New revision was blocked by old computation.")
            return original(snapshot)
        with patch.object(module,"_compute",side_effect=slow),ThreadPoolExecutor(max_workers=2) as pool:
            old=pool.submit(self.run_preview,1,parameters={"adjustments":{"exposure":.1}})
            self.assertTrue(entered.wait(10))
            newer=self.run_preview(2,parameters={"adjustments":{"exposure":.6}})
            self.assertEqual(newer["status"],"ready")
            release.set()
            stale=old.result(10)
        self.assertEqual(stale["status"],"superseded")
        self.assertIsNone(stale["preview_path"])
        self.assertIsNone(stale["source_preview_path"])
        status=self.preview.fast_preview_status("tone",self.base,2)
        self.assertEqual(status["preview_sha256"],newer["preview_sha256"])
        index=json.loads((self.project.root/".interactive-preview/index.json").read_text("utf-8"))
        self.assertEqual(sum(entry.get("role")=="output" for entry in index["entries"].values()),1)

    def test_identical_pending_request_reports_pending_without_duplicate_compute(self):
        from natural_shaping import interactive_preview as module
        entered,release=threading.Event(),threading.Event()
        original=module._compute
        def slow(snapshot):
            entered.set();self.assertTrue(release.wait(10));return original(snapshot)
        with patch.object(module,"_compute",side_effect=slow) as compute,ThreadPoolExecutor(max_workers=1) as pool:
            first=pool.submit(self.run_preview)
            self.assertTrue(entered.wait(10))
            duplicate=self.run_preview()
            self.assertEqual(duplicate["status"],"pending")
            self.assertIsNone(duplicate["preview_path"])
            release.set();first.result(10)
        self.assertEqual(compute.call_count,1)

    def test_late_failure_of_old_request_cannot_clear_new_success(self):
        from natural_shaping import interactive_preview as module
        entered,release=threading.Event(),threading.Event()
        original=module._compute
        def slow(snapshot):
            if snapshot["parameters"]["adjustments"]["exposure"]==.1:
                entered.set();self.assertTrue(release.wait(10))
                raise WorkflowError("old_failed","stale computation failed")
            return original(snapshot)
        with patch.object(module,"_compute",side_effect=slow),ThreadPoolExecutor(max_workers=1) as pool:
            old=pool.submit(self.run_preview,1,parameters={"adjustments":{"exposure":.1}})
            self.assertTrue(entered.wait(10))
            current=self.run_preview(2)
            release.set();stale=old.result(10)
        self.assertEqual(stale["status"],"superseded")
        self.assertEqual(self.preview.fast_preview_status("tone",self.base,2)["preview_sha256"],current["preview_sha256"])

    def test_source_adoption_during_unlocked_compute_invalidates_result(self):
        from natural_shaping import interactive_preview as module
        entered,release=threading.Event(),threading.Event()
        original=module._compute
        def slow(snapshot):
            entered.set();self.assertTrue(release.wait(10));return original(snapshot)
        with patch.object(module,"_compute",side_effect=slow),ThreadPoolExecutor(max_workers=1) as pool:
            future=pool.submit(self.run_preview)
            self.assertTrue(entered.wait(10))
            version=self.project.checkpoint(self.source,self.base)["version"]
            self.project.adopt(version["id"],self.base)
            release.set();result=future.result(10)
        self.assertEqual(result["status"],"source_stale")
        self.assertIsNone(result["preview_path"])
        self.assertIsNone(result["source_preview_path"])
        status=self.preview.fast_preview_status("tone",self.base,1)
        self.assertEqual(status["status"],"source_stale")
        self.assertIsNone(status["preview_path"])
        self.assertIsNone(status["source_preview_path"])

    def test_clear_while_computing_prevents_late_file_reappearance(self):
        from natural_shaping import interactive_preview as module
        entered,release=threading.Event(),threading.Event()
        original=module._compute
        def slow(snapshot):
            entered.set();self.assertTrue(release.wait(10));return original(snapshot)
        with patch.object(module,"_compute",side_effect=slow),ThreadPoolExecutor(max_workers=1) as pool:
            future=pool.submit(self.run_preview)
            self.assertTrue(entered.wait(10))
            self.preview.fast_preview_clear("tone")
            release.set();result=future.result(10)
        self.assertEqual(result["status"],"superseded")
        self.assertEqual(len(list((self.project.root/".interactive-preview").glob("*.png"))),0)

    def test_failed_compute_has_no_artifact_and_can_retry_same_request(self):
        with patch("natural_shaping.interactive_preview._compute",side_effect=WorkflowError("test_failed","test")):
            self.assert_code("test_failed",self.run_preview)
        self.assertEqual(self.preview.fast_preview_status("tone",self.base,1)["status"],"failed")
        self.assertEqual(self.run_preview()["status"],"ready")

    def test_status_never_returns_other_revision_or_unrelated_source(self):
        self.run_preview(2)
        self.assertIsNone(self.preview.fast_preview_status("tone",self.base,1)["preview_path"])
        self.assertIsNone(self.preview.fast_preview_status("tone",self.base,3)["preview_path"])
        self.assertEqual(self.preview.fast_preview_status("none",self.base,1)["status"],"expired")

    def test_native_tone_crop_matches_full_native_algorithm_at_one_to_one(self):
        fast=self.run_preview(parameters={"adjustments":{"exposure":.3},"crop_rect":[20,20,40,40]})
        native=Retouch(self.project).retouch_preview(self.base,{"exposure":.3})
        with Image.open(native["version"]["image_path"]) as opened:
            expected=opened.convert("RGBA").crop((20,20,60,60))
        self.assertEqual(self.image(fast).tobytes(),expected.tobytes())

    def test_finishing_uses_real_pixel_filter_without_versions(self):
        before=self.project.manifest_path.read_bytes()
        result=self.run_preview(kind="finishing",parameters={"zones":[{"id":"cloth","rect":[10,10,140,108],"luma":.6,"chroma":.6,"preserve_details":.4,"feather":8}]})
        neutral=self.run_preview(2,kind="finishing",parameters={"zones":[]})
        self.assertNotEqual(self.image(result).tobytes(),self.image(neutral).tobytes())
        self.assertEqual(self.project.manifest_path.read_bytes(),before)

    def test_native_finishing_crop_feather_does_not_restart_at_crop_edge(self):
        zone={"id":"cloth","rect":[10,10,140,108],"luma":.6,"chroma":.6,"preserve_details":.4,"feather":10}
        fast=self.run_preview(kind="finishing",parameters={"zones":[zone],"crop_rect":[35,35,60,60]})
        native=Finishing(self.project).finishing_preview(self.base,[zone])
        with Image.open(native["version"]["image_path"]) as opened:
            expected=opened.convert("RGBA").crop((35,35,95,95))
        # The crop's exterior two pixels use different bilateral context; the
        # untouched interior must use the actual same native noise algorithm.
        self.assertEqual(self.image(fast).crop((3,3,57,57)).tobytes(),expected.crop((3,3,57,57)).tobytes())

    def test_mask_affects_key_and_hard_frozen_preview_pixels(self):
        mask=self.mask([50,40,15,20])
        before=self.run_preview(parameters={"adjustments":{},"mask_id":mask["id"]},max_edge=160)
        after=self.run_preview(2,parameters={"adjustments":{"exposure":.9},"mask_id":mask["id"]},max_edge=160)
        self.assertEqual(self.image(before).crop((50,40,65,60)).tobytes(),self.image(after).crop((50,40,65,60)).tobytes())
        unmasked=self.run_preview(3,parameters={"adjustments":{"exposure":.9}},max_edge=160)
        self.assertNotEqual(after["cache_key"],unmasked["cache_key"])

    def test_zero_finishing_and_tone_are_identical_thumbnail_pixels(self):
        tone=self.run_preview(parameters={"adjustments":{}})
        finishing=self.run_preview(2,kind="finishing",parameters={"zones":[]})
        self.assertEqual(self.image(tone).tobytes(),self.image(finishing).tobytes())

    def test_bounded_lru_evicts_assets_and_status_does_not_return_missing_file(self):
        with patch("natural_shaping.interactive_preview.MAX_CACHE_ENTRIES",2):
            first=self.run_preview(parameters={"adjustments":{"exposure":.1}},session="one")
            self.run_preview(parameters={"adjustments":{"exposure":.2}},session="two")
            self.run_preview(parameters={"adjustments":{"exposure":.3}},session="three")
            self.assertFalse(Path(first["preview_path"]).exists())
            self.assertEqual(self.preview.fast_preview_status("one",self.base,1)["status"],"expired")
            self.assertEqual(len(list((self.project.root/".interactive-preview").glob("*.png"))),2)

    def test_session_limit_and_clear_release_slot_without_losing_other_active_output(self):
        with patch("natural_shaping.interactive_preview.MAX_SESSIONS",2):
            one=self.run_preview(session="one")
            two=self.run_preview(session="two",parameters={"adjustments":{"exposure":.6}})
            self.assert_code("preview_session_limit",self.run_preview,session="three")
            self.preview.fast_preview_clear("one")
            self.assertTrue(Path(two["preview_path"]).exists())
            self.assertEqual(self.run_preview(session="three")["status"],"ready")

    def test_corrupt_output_cache_is_not_presented_then_recomputed(self):
        first=self.run_preview()
        Path(first["preview_path"]).write_bytes(b"corrupt")
        self.assertEqual(self.preview.fast_preview_status("tone",self.base,1)["status"],"expired")
        second=self.run_preview(2)
        self.assertFalse(second["cache_hit"])
        self.assertEqual(second["status"],"ready")

    def test_full_clear_repairs_corrupt_index_and_preserves_unowned_files(self):
        result=self.run_preview()
        folder=Path(result["preview_path"]).parent
        (folder/"keep.txt").write_text("unowned")
        (folder/"index.json").write_text("not json")
        self.preview.fast_preview_clear()
        self.assertTrue((folder/"keep.txt").exists())
        self.assertEqual(self.run_preview()["status"],"ready")

    def test_no_stage_api_for_thumbnail_and_unknown_credentials_fail_closed(self):
        self.assert_code("invalid_argument",self.run_preview,parameters={"adjustments":{},"api_key":"secret"})
        self.assert_code("unknown_operation",dispatch,{"op":"fast_preview_adopt","project":str(self.project.root)})
        self.assert_code("invalid_argument",self.run_preview,revision=True)
        self.assert_code("invalid_argument",self.run_preview,session="../bad")
        self.assert_code("invalid_argument",self.run_preview,max_edge=0)
        self.assert_code("invalid_argument",self.run_preview,kind="model")

    def test_oversized_visible_finishing_work_is_refused(self):
        zones=[{"id":str(i),"rect":[0,0,160,128],"luma":1,"chroma":1,"feather":0} for i in range(12)]
        with patch("natural_shaping.interactive_preview.MAX_FILTER_PIXELS",1024):
            self.assert_code("preview_work_budget",self.run_preview,kind="finishing",parameters={"zones":zones},max_edge=32)

    def test_native_source_asset_tamper_cannot_reuse_cached_status(self):
        self.run_preview()
        path=self.project.root/self.project._version()["image"]["asset"]
        path.write_bytes(b"changed")
        self.assert_code("integrity_error",self.preview.fast_preview_status,"tone",self.base,1)

    def test_next_request_removes_crash_orphan_without_touching_foreign_file(self):
        first=self.run_preview()
        folder=Path(first["preview_path"]).parent
        orphan=folder/("1"*64+".png")
        orphan.write_bytes(b"orphan")
        foreign=folder/"keep.png"
        foreign.write_bytes(b"unowned")
        self.run_preview(2)
        self.assertFalse(orphan.exists())
        self.assertTrue(foreign.exists())

    def test_byte_budget_is_enforced_and_oversized_cache_result_has_no_display_path(self):
        with patch("natural_shaping.interactive_preview.MAX_CACHE_BYTES",10):
            result=self.run_preview()
        self.assertEqual(result["status"],"expired")
        self.assertIsNone(result["preview_path"])
        self.assertEqual(len(list((self.project.root/".interactive-preview").glob("*.png"))),0)

    def test_changed_slider_value_reuses_input_thumbnail_without_native_decode(self):
        self.run_preview()
        from natural_shaping import interactive_preview as module
        original=module.load_image
        def guarded(path):
            self.assertIn(".interactive-preview",str(path))
            return original(path)
        with patch.object(module,"load_image",side_effect=guarded):
            result=self.run_preview(2,parameters={"adjustments":{"exposure":.8}})
        self.assertFalse(result["cache_hit"])
        self.assertTrue(result["timing"]["input_cache_hit"])


if __name__=="__main__":
    unittest.main()

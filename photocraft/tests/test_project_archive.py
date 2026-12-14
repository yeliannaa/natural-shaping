"""Project bundle integrity and separation from disposable previews."""
import json
from pathlib import Path
import tempfile
import unittest
import zipfile
from PIL import Image

from natural_shaping import Project, WorkflowError
from natural_shaping.__main__ import dispatch
from natural_shaping.interactive_preview import CACHE_FOLDER
from natural_shaping.storage import file_digest


class ArchiveTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name).resolve()
        source = self.root/"source.png"
        Image.new("RGB", (37, 60), "pink").save(source)
        self.projects = [Project.create(self.root/i, source).root for i in ("one", "two")]
        self.pack = self.root/"tests.nsbundle"
        self.dest = self.root/"restored"

    def test_round_trip(self):
        root = self.projects[0]
        folder = root/CACHE_FOLDER
        folder.mkdir()
        cache = folder/("f"*64+".png")
        cache.write_bytes(b"cache")
        (folder/"notes.md").write_text("keep")
        report = dispatch(dict(op="project_storage_report", projects=self.projects))
        self.assertGreater(report["duplicate_logical_bytes"], 0)
        self.assertEqual(report["cache_bytes"], 5)
        summary = dispatch(dict(op="project_pack", projects=self.projects, destination=self.pack))
        self.assertTrue(cache.exists())
        with zipfile.ZipFile(self.pack) as z:
            self.assertEqual(len(z.namelist()), report["unique_count"]+1)
        request = dict(op="project_unpack", archive=self.pack, expected_sha256=summary["sha256"], destination=self.dest)
        with self.assertRaises(WorkflowError):
            dispatch({**request, "expected_sha256": "0"*64})
        self.assertFalse(self.dest.exists())
        restored = dispatch(request)
        for p, target in zip(self.projects, restored["restored"]):
            self.assertEqual(Project(p).data, Project(target).data)
            self.assertFalse((Path(target)/CACHE_FOLDER/cache.name).exists())
            for f in p.rglob("*"):
                if f.is_file() and f.name != ".natural-shaping.lock" and f != cache:
                    self.assertEqual(file_digest(f), file_digest(Path(target)/f.relative_to(p)))
        with self.assertRaises(WorkflowError):
            dispatch(request)

    def test_bad_paths_and_modified_source_fail_closed(self):
        for ps, dest in [(self.projects, self.projects[0]/"in.nsbundle"), (self.projects*2, self.pack)]:
            with self.assertRaises(WorkflowError):
                dispatch(dict(op="project_pack", projects=ps, destination=dest))
        p = Project(self.projects[0])
        (p.root/p.data["source"]["asset"]).write_bytes(b"broken")
        with self.assertRaises(WorkflowError):
            dispatch(dict(op="project_pack", projects=self.projects, destination=self.pack))
        self.assertFalse(self.pack.exists())

    def test_traversal_rejected_before_write(self):
        with zipfile.ZipFile(self.pack, "x") as z:
            z.writestr("index.json", json.dumps(dict(format=1, names=["one"],
                       files=[dict(project=0, path="../bad")])) )
        with self.assertRaises(WorkflowError):
            dispatch(dict(op="project_unpack", archive=self.pack, expected_sha256=file_digest(self.pack),
                          destination=self.dest))
        self.assertFalse(self.dest.exists())

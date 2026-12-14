"""Content-addressed assets are published complete and never replace existing files."""
from concurrent.futures import ThreadPoolExecutor
from io import BytesIO
from pathlib import Path
import hashlib
import os
import subprocess
import sys
import tempfile
import threading
import types
import unittest
from unittest.mock import patch

from PIL import Image, ImageCms
from natural_shaping import WorkflowError
from natural_shaping.images import image_asset, png_bytes
from natural_shaping.storage import put_asset
import natural_shaping.storage as storage


class AtomicAssetPublishTests(unittest.TestCase):
    def setUp(self):
        parent=Path(__file__).parent/'.tmp';parent.mkdir(exist_ok=True)
        self.temp=tempfile.TemporaryDirectory(prefix='atomic-asset-',dir=parent)
        self.root=Path(self.temp.name).resolve();self.data=b'fixture-bytes\x00'*16384
    def tearDown(self):self.temp.cleanup()
    def destination(self,data=None,extension='.png'):
        value=self.data if data is None else data
        return self.root/'assets'/(hashlib.sha256(value).hexdigest()+extension)
    def test_png_bytes_icc_alpha_and_original_source_compatibility(self):
        profile=ImageCms.ImageCmsProfile(ImageCms.createProfile('sRGB')).tobytes()
        image=Image.new('RGBA',(9,7),(30,80,120,255));image.putpixel((2,3),(100,50,30,33));image.info['icc_profile']=profile
        data=png_bytes(image);asset=image_asset(self.root,image)
        self.assertEqual((self.root/asset['asset']).read_bytes(),data)
        self.assertEqual(asset['sha256'],hashlib.sha256(data).hexdigest())
        with Image.open(BytesIO(data)) as reloaded:
            self.assertEqual(reloaded.getpixel((2,3)),(100,50,30,33));self.assertEqual(reloaded.info['icc_profile'],profile)
        source=put_asset(self.root,self.data,'.source');self.assertEqual((self.root/source['asset']).read_bytes(),self.data)
        self.assertEqual(put_asset(self.root,self.data,'.source'),source)
    def test_existing_incomplete_or_conflicting_asset_is_never_replaced(self):
        path=self.destination();path.parent.mkdir();path.write_bytes(b'pre-existing truncated asset')
        before=path.read_bytes()
        with self.assertRaises(WorkflowError) as error:put_asset(self.root,self.data)
        self.assertEqual(error.exception.code,'integrity_error');self.assertEqual(path.read_bytes(),before)
        self.assertEqual(list(path.parent.iterdir()),[path])
    def test_correct_existing_plain_asset_is_reused(self):
        path=self.destination();path.parent.mkdir();path.write_bytes(self.data)
        result=put_asset(self.root,self.data)
        self.assertEqual(self.root/result['asset'],path);self.assertEqual(path.read_bytes(),self.data)
    def test_final_links_inside_outside_and_dangling_are_rejected_without_touching_target(self):
        path=self.destination();path.parent.mkdir()
        inside=self.root/'inside.bin';inside.write_bytes(self.data)
        outside=self.root.parent/(self.root.name+'-outside.bin');outside.write_bytes(self.data)
        try:
            for target in (inside,outside,self.root/'missing.bin'):
                try:os.symlink(target,path)
                except (OSError,NotImplementedError) as exc:self.skipTest('Symlink creation unavailable: '+str(exc))
                try:
                    with self.assertRaises(WorkflowError):put_asset(self.root,self.data)
                    self.assertTrue(path.is_symlink())
                    if target.exists():self.assertEqual(target.read_bytes(),self.data)
                    else:self.assertFalse(target.exists())
                finally:path.unlink()
        finally:outside.unlink(missing_ok=True)
    def test_windows_reparse_attribute_is_rejected_even_if_not_symlink_mode(self):
        fake=types.SimpleNamespace(st_mode=0o100644,st_file_attributes=0x400)
        with patch.object(Path,'lstat',return_value=fake):self.assertTrue(storage._is_link_or_reparse(self.destination()))
    def test_outside_assets_directory_link_is_rejected(self):
        outside=self.root.parent/(self.root.name+'-outside-dir');outside.mkdir();link=self.root/'assets'
        try:
            try:os.symlink(outside,link,target_is_directory=True)
            except (OSError,NotImplementedError) as exc:self.skipTest('Symlink creation unavailable: '+str(exc))
            with self.assertRaises(WorkflowError) as error:put_asset(self.root,self.data)
            self.assertEqual(error.exception.code,'invalid_path');self.assertEqual(list(outside.iterdir()),[])
        finally:
            if link.is_symlink():
                if os.name=='nt':link.rmdir()
                else:link.unlink()
            outside.rmdir()
    def test_fsync_failure_before_publish_leaves_no_final_asset(self):
        with patch.object(storage.os,'fsync',side_effect=OSError('injected sync failure')):
            with self.assertRaises(OSError):put_asset(self.root,self.data)
        self.assertFalse(self.destination().exists())
        self.assertEqual(list((self.root/'assets').iterdir()),[])
        put_asset(self.root,self.data);self.assertEqual(self.destination().read_bytes(),self.data)
    def test_short_write_without_exception_is_not_published(self):
        original=Path.open
        class Partial:
            def __init__(self,stream):self.stream=stream
            def __enter__(self):return self
            def __exit__(self,*args):self.stream.close()
            def write(self,data):return self.stream.write(data[:len(data)//2])
        def open_(path,mode='r',*args,**kwargs):
            stream=original(path,mode,*args,**kwargs)
            return Partial(stream) if mode=='xb' and path.name.endswith('.tmp') else stream
        with patch.object(Path,'open',open_):
            with self.assertRaises(OSError):put_asset(self.root,self.data)
        self.assertFalse(self.destination().exists());self.assertEqual(list((self.root/'assets').iterdir()),[])
    def test_publish_failure_after_success_leaves_complete_reusable_asset(self):
        publish=storage._publish_asset_no_replace
        def fail_after(temporary,path):
            publish(temporary,path)
            raise OSError('injected after publication')
        with patch.object(storage,'_publish_asset_no_replace',side_effect=fail_after):
            with self.assertRaises(OSError):put_asset(self.root,self.data)
        self.assertEqual(self.destination().read_bytes(),self.data)
        put_asset(self.root,self.data);self.assertEqual(self.destination().read_bytes(),self.data)
    def test_competing_publishers_share_complete_asset(self):
        barrier=threading.Barrier(8)
        def run(_):barrier.wait();return put_asset(self.root,self.data)
        with ThreadPoolExecutor(max_workers=8) as pool:results=list(pool.map(run,range(8)))
        self.assertTrue(all(x==results[0] for x in results))
        self.assertEqual(self.destination().read_bytes(),self.data)
        self.assertEqual([p.name for p in self.destination().parent.iterdir()],[self.destination().name])
    def test_racing_conflicting_destination_is_preserved(self):
        def conflicting(_temporary,path):
            path.write_bytes(b'other-process-existing-file')
            raise FileExistsError('injected racing destination')
        with patch.object(storage,'_publish_asset_no_replace',side_effect=conflicting):
            with self.assertRaises(WorkflowError) as error:put_asset(self.root,self.data)
        self.assertEqual(error.exception.code,'integrity_error')
        self.assertEqual(self.destination().read_bytes(),b'other-process-existing-file')
    def test_link_created_during_publication_race_is_rejected(self):
        target=self.root/'race-target.bin';target.write_bytes(self.data)
        def linking(_temporary,path):
            try:os.symlink(target,path)
            except (OSError,NotImplementedError) as exc:self.skipTest('Symlink creation unavailable: '+str(exc))
            raise FileExistsError('racing link')
        with patch.object(storage,'_publish_asset_no_replace',side_effect=linking):
            with self.assertRaises(WorkflowError):put_asset(self.root,self.data)
        self.assertTrue(self.destination().is_symlink());self.assertEqual(target.read_bytes(),self.data)
    def test_final_path_not_visible_until_complete_bytes_are_synchronized(self):
        staged=threading.Event();release=threading.Event();original=storage._publish_asset_no_replace
        def pause(temporary,path):
            self.assertEqual(temporary.read_bytes(),self.data)
            self.assertFalse(path.exists());staged.set()
            if not release.wait(10):raise TimeoutError('test publish gate')
            original(temporary,path)
        try:
            with patch.object(storage,'_publish_asset_no_replace',side_effect=pause):
                with ThreadPoolExecutor(max_workers=1) as pool:
                    future=pool.submit(put_asset,self.root,self.data)
                    self.assertTrue(staged.wait(10));self.assertFalse(self.destination().exists())
                    release.set();result=future.result(timeout=10)
            self.assertEqual((self.root/result['asset']).read_bytes(),self.data)
        finally:release.set()
    def test_existing_temp_collision_is_not_deleted(self):
        path=self.destination();path.parent.mkdir();temp=path.with_name('.'+path.name+'.'+'a'*32+'.tmp')
        temp.write_bytes(b'pre-existing user file')
        class Fixed:hex='a'*32
        with patch.object(storage.uuid,'uuid4',return_value=Fixed()):
            with self.assertRaises(FileExistsError):put_asset(self.root,self.data)
        self.assertEqual(temp.read_bytes(),b'pre-existing user file');self.assertFalse(path.exists())
    def test_platform_publication_primitives_are_no_replace(self):
        with patch.object(storage.os,'name','nt'),patch.object(storage.os,'rename') as rename:
            storage._publish_asset_no_replace('temporary','destination');rename.assert_called_once_with('temporary','destination')
        with patch.object(storage.os,'name','posix'),patch.object(storage.os,'link') as link:
            storage._publish_asset_no_replace('temporary','destination');link.assert_called_once_with('temporary','destination')
    def test_process_death_before_and_after_publication_recovers(self):
        project=Path(__file__).resolve().parents[1]
        for where in ('before','after'):
            root=self.root/where;root.mkdir()
            script='''import os,sys\nfrom pathlib import Path\nimport natural_shaping.storage as st\noriginal=st._publish_asset_no_replace\ndef crash(tmp,dest):\n    if sys.argv[2]=='after': original(tmp,dest)\n    os._exit(73)\nst._publish_asset_no_replace=crash\nst.put_asset(Path(sys.argv[1]),b"asset-crash-fixture"*4096)\n'''
            proc=subprocess.run([sys.executable,'-c',script,str(root),where],cwd=project,timeout=30)
            self.assertEqual(proc.returncode,73)
            data=b'asset-crash-fixture'*4096;dest=root/'assets'/(hashlib.sha256(data).hexdigest()+'.png')
            if where=='before':self.assertFalse(dest.exists())
            else:self.assertEqual(dest.read_bytes(),data)
            leftovers=list((root/'assets').glob('*.tmp'))
            if where=='before' or os.name!='nt':self.assertTrue(leftovers)
            record=put_asset(root,data);self.assertEqual((root/record['asset']).read_bytes(),data)
            self.assertTrue(all(p.exists() for p in leftovers),'Do not remove unknown crash leftovers')
    def test_process_death_during_temp_write_never_exposes_partial_final(self):
        project=Path(__file__).resolve().parents[1]
        script='''import os,sys\nfrom pathlib import Path\nimport natural_shaping.storage as st\noriginal=Path.open\nclass Partial:\n    def __init__(self,f): self.f=f\n    def __enter__(self): return self\n    def __exit__(self,*args): self.f.close()\n    def write(self,data):\n        self.f.write(data[:len(data)//2]); self.f.flush(); os._exit(74)\ndef open_(path,mode='r',*args,**kw):\n    f=original(path,mode,*args,**kw)\n    return Partial(f) if mode=='xb' and path.name.endswith('.tmp') else f\nPath.open=open_\nst.put_asset(Path(sys.argv[1]),b"mid-write-fixture"*8192)\n'''
        proc=subprocess.run([sys.executable,'-c',script,str(self.root)],cwd=project,timeout=30)
        self.assertEqual(proc.returncode,74)
        data=b'mid-write-fixture'*8192;dest=self.destination(data)
        self.assertFalse(dest.exists());leftovers=list((self.root/'assets').glob('*.tmp'))
        self.assertEqual(len(leftovers),1);self.assertTrue(0<leftovers[0].stat().st_size<len(data))
        result=put_asset(self.root,data);self.assertEqual((self.root/result['asset']).read_bytes(),data)
        self.assertTrue(leftovers[0].exists(),'Do not delete another process crash artifact')


if __name__=='__main__':unittest.main()

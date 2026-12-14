"""Offline test fixtures: tiny numeric grids, no photographs, no model calls."""
import hashlib, importlib.util, json, struct, subprocess, sys, tempfile, unittest, zlib
from pathlib import Path
here = Path(__file__).resolve().parent
package = here.parent / 'natural-shaping'
script=package/'scripts/audit_mask_paths.py'
loader=importlib.util.spec_from_file_location('audit_paths',script)
app=importlib.util.module_from_spec(loader);loader.loader.exec_module(app)
def chunk(kind,data):
    return struct.pack('>I',len(data))+kind+data+struct.pack('>I',zlib.crc32(kind+data)&0xffffffff)
def fixture(w,h,fn=lambda x,y:0,orientation=None,depth=8):
    raw=b'\x89PNG\r\n\x1a\n'+chunk(b'IHDR',struct.pack('>IIBBBBB',w,h,depth,0,0,0,0))
    if orientation:
        tiff=b'II'+struct.pack('<HIHHHIHIH',42,8,1,274,3,1,orientation,0,0)
        raw+=chunk(b'eXIf',tiff)
    lines=b''.join(b'\0'+b''.join(int(fn(x,y)).to_bytes(depth//8,'big') for x in range(w)) for y in range(h))
    return raw+chunk(b'IDAT',zlib.compress(lines))+chunk(b'IEND',b'')
def save(p,obj):p.write_text(json.dumps(obj),'utf8')
def h(p):return hashlib.sha256(p.read_bytes()).hexdigest()
def box(x,y):
    return (x in [2,8] and 2<=y<=8 or y in [2,8] and 2<=x<=8)
def ring():return dict(name='loop',points=[[2,2],[8,2],[8,8],[2,8]],expect='keep',closed=True)
class NumericTests(unittest.TestCase):
    def setUp(self):
        self.dir=tempfile.TemporaryDirectory(prefix='mask-probe-',dir=here)
        self.addCleanup(self.dir.cleanup)
        self.f=Path(self.dir.name).resolve()
        self.assertEqual(self.f.parent,here)
        self.src,self.mask,self.plan,self.report=[self.f/name for name in ['src.png','mask.png','plan.json','mask-run.json']]
        self.src.write_bytes(fixture(12,10,orientation=6))
        self.mask.write_bytes(fixture(10,12,lambda x,y:255*box(x,y)))
        self.spec=dict(source_sha256=h(self.src),size=[10,12],paths=[ring()])
        self.info=dict(status='passed',inputs=[dict(source_sha256_before=h(self.src),source_sha256_after=h(self.src),
            source_stored_size=[12,10],source_exif_orientation=6,inference_size=[10,12],mask_size=[10,12],
            source_unchanged=True,mask_mode='L',mask_bit_depth=8,mask_sha256=h(self.mask))])
    def call(self,manual=True):
        if manual:self.spec['mask_sha256']=h(self.mask)
        save(self.plan,self.spec);save(self.report,self.info)
        return app.inspect(self.src,self.mask,self.plan,None if manual else self.report)
    def test_intact_but_no_auto_accept(self):
        r=self.call(False);self.assertEqual(r['paths'][0]['samples'],24)
        self.assertEqual(r['paths'][0]['flagged'],0)
        self.assertEqual(r['status'],'visual_review_required')
    def test_broken_around_start(self):
        self.mask.write_bytes(fixture(10,12,lambda x,y:255*(box(x,y) and not (x<=4 and y<=3))))
        r=self.call()['paths'][0]
        self.assertEqual(r['longest_flagged'],{'samples':4,'start':(2,3),'end':(4,2),'crosses_origin':True})
    def test_missing_all(self):
        self.mask.write_bytes(fixture(10,12))
        r=self.call()['paths'][0]
        self.assertEqual(r['longest_flagged']['samples'],24)
    def test_open_path_never_bridges(self):
        self.spec['paths'][0].update(closed=False,points=[[2,2],[8,2],[8,8]])
        r=self.call()['paths'][0]
        self.assertEqual((r['samples'],r['flagged']),(13,0))
    def test_hidden_gap_not_drawn(self):
        self.spec['paths']=[dict(name='a',points=[[2,3],[2,6]],expect='keep'),dict(name='b',points=[[8,3],[8,6]],expect='keep')]
        self.assertEqual([x['flagged'] for x in self.call()['paths']],[0,0])
    def test_false_positive_near_hair(self):
        self.spec['paths']=[dict(name='hair',expect='keep',points=[[3,4],[3,6]],radius=1)]
        q=self.call()['paths'][0]
        self.assertEqual((q['flagged'],q['nearby_only']),(0,3))
    def test_filled_interior(self):
        self.mask.write_bytes(fixture(10,12,lambda x,y:255))
        self.spec['paths'].append(dict(name='hole',expect='clear',points=[[4,4],[6,4]]))
        self.assertEqual([r['flagged'] for r in self.call()['paths']],[0,3])
    def test_clearance_and_level(self):
        self.mask.write_bytes(fixture(10,12,lambda x,y:110 if x==2 else 0))
        self.spec['paths']=[dict(name='gap',expect='clear',points=[[3,4],[3,7]],radius=1)]
        self.assertEqual(self.call()['paths'][0]['flagged'],0)
        self.spec['paths'][0]['level']=100
        self.assertEqual(self.call()['paths'][0]['flagged'],4)
    def test_invariants(self):
        for p,q in [([1,1],[2,3]),([2,2],[1,4]),([1,4],[7,1]),([7,1],[2,3])]:
            self.assertEqual(app.samples([p,q],False,(10,9)),app.samples([q,p],False,(10,9))[::-1])
        for n in range(2,9):
            for b in range(2**n):
                flags=[bool((b>>j)&1) for j in range(n)]
                longest=app.longest(flags,list(range(n)),True)
                want=max((next((i for i in range(n) if not flags[(j+i)%n]),n)for j in range(n)))
                self.assertEqual(longest['samples'] if longest else 0,want)
    def test_bad_binding(self):
        self.src.write_bytes(fixture(12,10,lambda i,j:2,orientation=6))
        with self.assertRaisesRegex(ValueError,'source hash'):self.call()
    def test_bad_report(self):
        self.info['inputs'][0]['source_unchanged']=False
        with self.assertRaises(ValueError):self.call(False)
    def test_unrelated_same_size_mask(self):
        self.mask.write_bytes(fixture(10,12))
        with self.assertRaises(ValueError):self.call(False)
    def test_bad_oriented_canvas(self):
        self.spec['size']=[12,10]
        with self.assertRaises(ValueError):self.call()
    def test_failed_warm_run(self):
        self.info['status']='failed'
        self.assertEqual(self.call(False)['report_status'],'failed')
    def test_bad_arrays(self):
        for kw in [dict(radius=-1),dict(level=0),dict(closed='yes'),dict(points=[[0,0],[9,12]]),dict(points=[[3,3],[3,3]]),dict(points=[[True,2],[3,2]]),dict(threshold=88)]:
            self.spec['paths']=[dict(ring(),**kw)]
            with self.assertRaises(ValueError):self.call()
    def test_non_native_or_wrong_dimensions(self):
        for raw in [fixture(10,12,depth=16),fixture(12,10),fixture(10,12,orientation=3)]:
            self.mask.write_bytes(raw)
            with self.assertRaises(ValueError):self.call()
    def test_cli(self):
        self.call(False)
        before={p:h(p)for p in self.f.iterdir()}
        args=[sys.executable,'-B',str(script),'--source',str(self.src),'--mask',str(self.mask),'--plan',str(self.plan)]
        cp=subprocess.run(args+['--report',str(self.report)],capture_output=True)
        self.assertEqual(cp.returncode,0,cp.stderr);self.assertIn('paths',json.loads(cp.stdout))
        self.assertEqual(before,{p:h(p)for p in self.f.iterdir()})
        cp=subprocess.run(args,capture_output=True)
        self.assertEqual(cp.returncode,2)
        self.assertEqual(json.loads(cp.stderr)['status'],'invalid_input')
if __name__=='__main__':unittest.main()

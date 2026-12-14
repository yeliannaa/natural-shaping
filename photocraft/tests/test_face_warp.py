"""Regression checks for the landmark-bound face preview. No external image or model."""
from copy import deepcopy
from importlib.util import find_spec
import json
from pathlib import Path
import tempfile
import unittest

from PIL import Image, ImageCms

from natural_shaping import WorkflowError
from natural_shaping.__main__ import dispatch
from natural_shaping.face_warp import _field, _frame, render_face, FEATURES
from natural_shaping.storage import file_digest


def template():
    points = [[145., 145.] for _ in range(478)]
    for k, xy in {33:(108,100),133:(132,100),362:(168,100),263:(192,100),
                  468:(120,100),473:(180,100),159:(120,94),145:(120,106),
                  386:(180,94),374:(180,106),61:(129,160),291:(171,160),
                  13:(150,161),17:(150,168),172:(102,160),397:(198,160),152:(150,196)}.items():
        points[k] = list(xy)
    return points


@unittest.skipUnless(find_spec("cv2") and find_spec("numpy"), "optional edge-workflow")
class FaceWarpTests(unittest.TestCase):
    def setUp(self):
        import numpy as np
        self.np = np
        self.guides = template()
        y,x=np.indices((300,300))
        self.image = Image.fromarray(np.uint8(np.stack([x*9, y*11, x+y],axis=2)%256)).convert("RGBA")
        self.image.info["icc_profile"] = ImageCms.ImageCmsProfile(ImageCms.createProfile("sRGB")).tobytes()

    def test_zero_and_raster_bounds(self):
        before = self.image.tobytes()
        out, info = render_face(self.image,self.guides,{})
        self.assertEqual(out.tobytes(),before)
        self.assertEqual(info["peak_px"],0)
        out, info = render_face(self.image,self.guides,dict(eye_size=.75,smile=.58,jaw_width=-.5,chin_lift=.25))
        self.assertNotEqual(out.tobytes(),before)
        self.assertEqual(self.image.tobytes(),before)
        self.assertEqual(self.image.info,out.info)
        self.assertEqual(out.crop((0,0,300,36)).tobytes(),self.image.crop((0,0,300,36)).tobytes())
        self.assertLessEqual(info["gradient_bound"],.35)
        self.assertFalse(info["automatic_adoption"])

    def test_head_coordinates_and_signed_response(self):
        np = self.np
        _, _, _, points = _frame(np, self.guides, (300,300))
        def offset(i,**params):
            return _field(np,*points[i],points,{**dict.fromkeys(FEATURES,0.),**params})
        self.assertLess(offset(33,eye_size=.8)[0],0)
        self.assertGreater(offset(133,eye_size=.8)[0],0)
        self.assertLess(offset(159,eye_size=.8)[1],0)
        self.assertGreater(offset(145,eye_size=.8)[1],0)
        self.assertLess(offset(61,smile=.6)[1],0)
        self.assertAlmostEqual(offset(61,smile=.6)[1], -2*offset(61,smile=-.6)[1])
        self.assertEqual(offset(13,smile=1), (0.,0.))
        self.assertGreater(offset(172,jaw_width=-.7)[0],0)
        self.assertLess(offset(397,jaw_width=-.7)[0],0)
        self.assertEqual(offset(152,jaw_width=-.7),(0.,0.))
        self.assertLess(offset(152,chin_lift=.6)[1],0)

    def test_rotation_equivariance(self):
        np = self.np
        params = dict(eye_size=.52, smile=.7, jaw_width=-.6, chin_lift=.3)
        direct,_ = render_face(self.image,self.guides,params)
        rotated = self.image.transpose(Image.Transpose.ROTATE_90)
        guides = [[y,299-x] for x,y in self.guides]
        out,_ = render_face(rotated,guides,params)
        err = abs(np.asarray(out,dtype=float)-np.rot90(np.asarray(direct,dtype=float)))
        self.assertLess(err.mean(),.005)

    def test_invalid_and_missing_visibility(self):
        for params in ({"smile":1.1},{"smile":float("nan")},{"jaw":.7},{"eye_size":True}):
            with self.assertRaises(WorkflowError):
                render_face(self.image,self.guides,params)
        for i,xy in ((468,[1,1]),(152,[121,108]),(397,[150,160]),(145,[120,90])):
            pts=deepcopy(self.guides)
            pts[i]=xy
            with self.assertRaises(WorkflowError):
                render_face(self.image,pts,{"smile":.3})
        with self.assertRaises(WorkflowError):
            render_face(self.image,self.guides,{"smile":.3},Image.new("L",self.image.size,0))

    def test_protection_blocks_sampling_across_boundary(self):
        np = self.np
        mask = Image.new("L", self.image.size, 255)
        mask.paste(0,(0,0,129,300))
        other = self.image.copy()
        other.paste((0,0,0,255),(0,0,129,300))
        first,_ = render_face(self.image,self.guides,{"smile":.65},mask)
        second,_ = render_face(other,self.guides,{"smile":.65},mask)
        self.assertTrue(np.array_equal(np.array(first)[:,:129],np.array(self.image)[:,:129]))
        self.assertTrue(np.array_equal(np.array(first)[:,129:],np.array(second)[:,129:]))
        self.assertNotEqual(first.tobytes(),self.image.tobytes())

    def test_dispatch_sha_and_no_replace(self):
        with tempfile.TemporaryDirectory(dir=Path(__file__).resolve().parent) as t:
            root=Path(t)
            self.image.save(root/"a.png")
            record=dict(points=self.guides,size=list(self.image.size),source_sha256=file_digest(root/"a.png"))
            (root/"points.json").write_text(json.dumps(record),"utf8")
            req=dict(op="face_liquify_preview",source=str(root/"a.png"),guides=str(root/"points.json"),
                     job=str(root/"new"),parameters=dict(smile=.6))
            result=dispatch(req)
            self.assertTrue(result["difference"]["icc_exact"])
            self.assertEqual(file_digest(Path(result["preview"])),result["sha256"])
            with self.assertRaises(WorkflowError):
                dispatch(req)
            Image.new("RGB",self.image.size).save(root/"a.png")
            with self.assertRaises(WorkflowError):
                dispatch({**req,"job":str(root/"changed")})
            self.assertFalse((root/"changed").exists())

    def test_independent_eyes_and_explicit_zero_override(self):
        left, info = render_face(self.image, self.guides, {"eye_size": .8, "right_eye_size": 0})
        same, _ = render_face(self.image, self.guides, {"left_eye_size": .8})
        self.assertEqual(left.tobytes(), same.tobytes())
        self.assertEqual(left.crop((165,70,210,130)).tobytes(), self.image.crop((165,70,210,130)).tobytes())
        self.assertNotEqual(left.tobytes(), self.image.tobytes())
        self.assertEqual(info["policy"]["effective"]["right_eye_size"], 0)
        right, _ = render_face(self.image, self.guides, {"right_eye_size": -.7})
        self.assertNotEqual(right.tobytes(), self.image.tobytes())
        self.assertEqual(right.crop((90,70,135,130)).tobytes(), self.image.crop((90,70,135,130)).tobytes())

    def test_automatic_occlusion_is_symmetric_and_reviewable(self):
        for name, cx in (("right",180), ("left",120)):
            im = self.image.copy()
            im.paste((18,24,22,255), (cx-11,89,cx+12,112))
            out, report = render_face(im, self.guides, {name+"_eye_size":.8})
            eye = report["policy"]["eyes"][name]
            self.assertEqual(eye["reason"], "possible_occlusion")
            self.assertEqual(out.tobytes(), im.tobytes())
            manual, info = render_face(im, self.guides, {name+"_eye_size":.8, name+"_eye_visibility":"visible"})
            self.assertEqual(info["policy"]["eyes"][name]["reason"], "manual_visible")
            self.assertNotEqual(manual.tobytes(), im.tobytes())
            joint,_ = render_face(im, self.guides, dict(eye_size=.8, smile=.7, expression_link=1, jaw_width=-.8))
            box = (cx-13,91,cx+14,110)
            self.assertEqual(joint.crop(box).tobytes(), im.crop(box).tobytes())

    def test_protected_colours_cannot_change_occlusion_policy(self):
        mask = Image.new("L", self.image.size, 255)
        mask.paste(0, (165,80,195,120))
        params = dict(eye_size=.6, right_eye_visibility="visible", expression_link=.8, smile=.6)
        changed = self.image.copy()
        changed.paste((255,255,255,255), (165,80,195,120))
        a, ra = render_face(self.image, self.guides, params, mask)
        b, rb = render_face(changed, self.guides, params, mask)
        self.assertEqual(ra["policy"], rb["policy"])
        self.assertEqual(ra["policy"]["eyes"]["right"]["reason"], "masked")
        self.assertTrue(self.np.array_equal(self.np.asarray(a)[self.np.asarray(mask)>0],
                                          self.np.asarray(b)[self.np.asarray(mask)>0]))

    def test_link_lifts_lower_lid_and_cheek_only_on_visible_side(self):
        np = self.np
        _,_,_,p = _frame(np, self.guides, self.image.size)
        params = dict(smile=.65, expression_link=.8, right_hidden=True, jaw_width=0, chin_lift=0)
        self.assertLess(_field(np,*p[145],p,params)[1], 0.)
        self.assertLess(_field(np,p[145][0],p[145][1]+.24,p,params)[1], 0.)
        for i in (468, 473, 374, 13):
            self.assertEqual(_field(np,*p[i],p,params), (0.,0.))
        for value in (0., -.6):
            a,_ = render_face(self.image,self.guides,dict(smile=value,expression_link=1))
            b,_ = render_face(self.image,self.guides,dict(smile=value))
            self.assertEqual(a.tobytes(), b.tobytes())

    def test_protect_jaw_does_not_undo_smile_or_change_contour(self):
        np = self.np
        _,_,_,p = _frame(np, self.guides, self.image.size)
        base = dict(smile=.65, jaw_width=0., chin_lift=0.)
        joint = dict(base, jaw_width=-.42)
        safe = dict(joint, lip_protection=1.)
        for i in (61,291,13):
            self.assertTrue(np.allclose(_field(np,*p[i],p,base), _field(np,*p[i],p,safe)))
        for i in (172,397):
            self.assertTrue(np.allclose(_field(np,*p[i],p,joint), _field(np,*p[i],p,safe)))
        self.assertGreater(_field(np,*p[61],p,joint)[0], _field(np,*p[61],p,safe)[0])

    def test_pose_confidence_ignores_hidden_eye_and_mirrors(self):
        for sign in (-1,1):
            pts = deepcopy(self.guides)
            pts[13][0] += sign*5
            pts[172][0] += -sign*8
            pts[397][0] += -sign*8
            params = dict(right_eye_visibility="hidden", smile=.45, jaw_width=-.35)
            out,info = render_face(self.image,pts,params)
            neutral,other = render_face(self.image,pts,dict(params,pose_balance=0.))
            self.assertGreater(sign*info["policy"]["pose_asymmetry"], .1)
            self.assertEqual(other["policy"]["pose_asymmetry"], 0.)
            self.assertNotEqual(out.tobytes(), neutral.tobytes())

    def test_small_face_limits_sliders_and_keeps_safety_bound(self):
        pts = [[x*.4,y*.4] for x,y in self.guides]
        params = dict(eye_size=1, smile=1, jaw_width=-1, chin_lift=1,
                      expression_link=1, lip_protection=1)
        for points,small in [(pts,True),(self.guides,False)]:
            result, r = render_face(self.image,points,params)
            policy = r["policy"]
            self.assertEqual(r["low_resolution_warning"],small)
            self.assertEqual(bool(policy["limited"]),small)
            for k in ("smile","jaw_width","chin_lift"):
                self.assertLessEqual(abs(policy["effective"][k]),policy["native_limits"][k]+.00001)
            self.assertEqual(r["color_sampling_passes"],1)
            self.assertLessEqual(r["gradient_bound"],.35)
            self.assertNotEqual(result.tobytes(),self.image.tobytes())

    def test_strong_transition_keeps_neutral_and_midrange(self):
        for level in (0., .4, .55, .72, .9, 1.):
            _, r = render_face(self.image, self.guides,
                               dict(smile=level, jaw_width=-level, chin_lift=level))
            eff = r["policy"]["effective"]
            for key in ("jaw_width", "chin_lift", "smile"):
                coeff = eff[key+"_blend"]
                if level <= .55:
                    self.assertEqual(coeff, 0.)
                elif level < 1.:
                    self.assertTrue(0 < coeff < 1.)
                else:
                    self.assertAlmostEqual(coeff, 1.)
        # No jump as the strong branch is introduced.
        a,_ = render_face(self.image, self.guides, dict(smile=.55, jaw_width=-.55, chin_lift=.55))
        b,_ = render_face(self.image, self.guides, dict(smile=.550001, jaw_width=-.550001, chin_lift=.550001))
        self.assertLess(abs(self.np.asarray(a,dtype=float)-self.np.asarray(b,dtype=float)).mean(),.002)

    def test_contour_tangent_and_no_lip_centre_pull(self):
        from natural_shaping.face_warp import _contour, _lip_zone
        np=self.np
        _,_,_,p=_frame(np,self.guides,self.image.size)
        # Offset one side to make a discontinuity at the tip detectable.
        p[397] += np.array([-.12,.06])
        x,y=p[152]
        h=y/1.6
        step=.0001
        a,b,c=(_contour(np, x+t, y-.05, p, h) for t in (-step,0.,step))
        self.assertLess(abs(a+c-2*b)/step, .002)
        self.assertGreater(b,.90)
        self.assertEqual(_contour(np,*p[13],p,h),0.)
        self.assertAlmostEqual(_lip_zone(np,*p[13],p,1.),1.)
        self.assertAlmostEqual(_lip_zone(np,*p[397],p,1.),0.)

    def test_wider_jaw_is_affine_across_lips_with_or_without_smile(self):
        np = self.np
        _,_,_,p = _frame(np,self.guides,self.image.size)
        p[61] += [-.02,.045]
        p[291] += [-.04,-.035]
        x,y = np.linspace(p[61],p[291],21).T
        for smile in (0.,.9):
            alone = dict(smile=smile, chin_lift=.6, jaw_width=0., pose=.16)
            wide = dict(alone, jaw_width=.9, lip_protection=.06)
            baseline = np.array(_field(np,x,y,p,alone))
            added = np.array(_field(np,x,y,p,wide))-baseline
            self.assertTrue(np.allclose(added[1],0.))
            self.assertTrue(np.allclose(np.diff(added[0],n=2),0.))
            self.assertGreater(added[0,-1]-added[0,0],.025)
            frozen = dict(wide, lip_protection=1.)
            self.assertTrue(np.allclose(_field(np,x,y,p,frozen),baseline))
            for key in (172,397):
                self.assertTrue(np.allclose(_field(np,*p[key],p,wide),
                                            _field(np,*p[key],p,frozen)))

    def test_chin_scales_with_face_not_only_resolution(self):
        np = self.np
        from natural_shaping.face_controls import parse_controls, resolve
        eyes = {side:dict(hidden=False) for side in ("left","right")}
        def travel(height, spacing, amount, lip):
            _,_,_,p = _frame(np,self.guides,self.image.size)
            p[152][1],p[17][1] = height,lip
            out,_ = resolve(np,parse_controls(dict(chin_lift=amount)),eyes,spacing,p)
            self.assertLessEqual(out["chin_depth"],.31*(height-lip))
            return -_field(np,*p[152],p,out)[1]
        values = [travel(1.72,29.,v,1.26) for v in (0.,.25,.55,.75,.90,1.)]
        self.assertTrue(np.all(np.diff(values)>0.))
        self.assertGreater(values[-1],.11)
        self.assertLess(travel(1.52,29.,1.,1.17),.06)
        self.assertGreater(values[-1],.88*travel(1.72,58.,1.,1.26))
        self.assertLess(travel(1.72,29.,-1.,1.26),0.)
        self.assertLess(travel(1.72,29.,1.,1.62),.032)

    def test_crowded_jaw_guard_keeps_chin_independent(self):
        points = deepcopy(self.guides)
        points[172] = [124,160]
        # Keep the overall jaw span valid while crowding one commissure.
        points[397] = [204,160]
        with self.assertRaisesRegex(WorkflowError, "嘴角与下颌点过近"):
            render_face(self.image,points,dict(jaw_width=.8,smile=.65))
        _,report = render_face(self.image,points,dict(chin_lift=1.))
        self.assertLessEqual(report["gradient_bound"],.35)

    def test_full_eye_cheek_link_keeps_mouth_strength(self):
        out,ra=render_face(self.image,self.guides,dict(smile=1,expression_link=1))
        reference,rb=render_face(self.image,self.guides,dict(smile=1,expression_link=0))
        self.assertEqual(ra["policy"]["field_scale"],rb["policy"]["field_scale"])
        mouth=(118,150,182,176)
        self.assertEqual(out.crop(mouth).tobytes(),reference.crop(mouth).tobytes())
        self.assertNotEqual(out.tobytes(),reference.tobytes())

    def test_strong_combinations_preserve_mask_and_single_sampling(self):
        m = Image.new("L", self.image.size, 255)
        m.paste(0,(0,0,109,300))
        for sign in (-1.,1.):
            out, info = render_face(self.image, self.guides,
                dict(smile=sign, eye_size=sign, jaw_width=-sign, chin_lift=sign,
                     expression_link=.75, right_eye_visibility="hidden"), m)
            self.assertLessEqual(info["gradient_bound"],.35)
            self.assertEqual(info["color_sampling_passes"],1)
            for box in ((0,0,109,300),(170,91,190,110)):
                self.assertEqual(out.crop(box).tobytes(),self.image.crop(box).tobytes())

    def open_mouth(self):
        pts = deepcopy(self.guides)
        for k,point in {
            0:(150,151), 13:(150,157), 14:(150,164), 17:(150,172),
            80:(136,159),82:(144,157),312:(156,157),310:(164,159),
            88:(136,162),87:(144,164),317:(156,164),318:(164,162)
        }.items():
            pts[k] = list(point)
        return pts

    def test_lip_edges_keep_opening_and_other_edge_still(self):
        np = self.np
        points=self.open_mouth()
        _,_,_,p=_frame(np,points,self.image.size)
        for name,target,other in (("upper_lip",0,17),("lower_lip",17,0)):
            for amount in (-1.,1.):
                out,r=render_face(self.image,points,{name:amount})
                eff=r["policy"]["effective"]
                self.assertEqual(r["policy"]["inner_lip_gap_px"],7.)
                self.assertLess(amount*_field(np,*p[target],p,eff)[1],0.)
                for k in (61,291,13,14,80,82,312,310,88,87,317,318,other):
                    self.assertTrue(np.allclose(_field(np,*p[k],p,eff),0.),(name,k))
                self.assertTrue(np.array_equal(np.asarray(out)[158:164,144:157],
                                               np.asarray(self.image)[158:164,144:157]))
                self.assertLessEqual(r["gradient_bound"],.35)
                self.assertEqual(r["color_sampling_passes"],1)

    def test_lip_rim_validation_and_zero_defaults(self):
        for name,v in (("upper_lip",True),("lower_lip",float("nan")),("lower_lip",1.02)):
            with self.assertRaises(WorkflowError):
                render_face(self.image,self.open_mouth(),{name:v})
        for index,point in ((0,[150,161]),(14,[150,173]),(82,[166,157])):
            bad=self.open_mouth()
            bad[index]=point
            with self.assertRaises(WorkflowError):
                render_face(self.image,bad,dict(upper_lip=-.6))
            base,_=render_face(self.image,bad,dict(smile=.75))
            neutral,_=render_face(self.image,bad,dict(smile=.75,upper_lip=0.,lower_lip=0.))
            self.assertEqual(base.tobytes(),neutral.tobytes())

    def test_narrowing_does_not_bow_the_seam(self):
        np=self.np
        _,_,_,p=_frame(np,self.open_mouth(),self.image.size)
        x,y=np.linspace(p[61],p[291],29).T
        ctrl=dict(jaw_width=-.9,chin_lift=0.,smile=0.,pose=.18,perspective=.65,opening=.15)
        dx,dy=_field(np,x,y,p,ctrl)
        self.assertTrue(np.allclose(np.diff(dx,n=2),0.))
        self.assertGreater(dx[0]-dx[-1],.025)
        self.assertAlmostEqual(np.ptp(dy),0.)
        ctrl["smile"]=.9
        ctrl["lip_protection"]=1.
        safe=_field(np,x,y,p,ctrl)
        ctrl["jaw_width"]=0.
        self.assertTrue(np.allclose(safe,_field(np,x,y,p,ctrl)))

    def test_perspective_requires_matching_evidence(self):
        pts=self.open_mouth()
        pts[172][0]-=14
        pts[397][0]-=7
        pts[13][0]+=5
        params=dict(jaw_width=-.8,smile=.8)
        _,r=render_face(self.image,pts,params)
        self.assertGreater(r["policy"]["effective"]["perspective"],.2)
        for balance,x in ((0.,155.),(1.,145.)):
            pts[13][0]=x
            _,r=render_face(self.image,pts,dict(params,pose_balance=balance))
            self.assertEqual(r["policy"]["effective"]["perspective"],0.)

    def test_signed_lips_rotate_together_and_keep_mask(self):
        np=self.np
        pts=self.open_mouth()
        mask=Image.new("L",self.image.size,255)
        mask.paste(0,(0,0,123,300))
        params=dict(upper_lip=.75,lower_lip=-.65,smile=.9,jaw_width=-.8,chin_lift=.6)
        a,r=render_face(self.image,pts,params,mask)
        rotated=self.image.transpose(Image.Transpose.ROTATE_90)
        b,_=render_face(rotated,[[y,299-x] for x,y in pts],params,
                        mask.transpose(Image.Transpose.ROTATE_90))
        self.assertLess(abs(np.asarray(b,float)-np.rot90(np.asarray(a,float))).mean(),.005)
        self.assertTrue(np.array_equal(np.asarray(a)[:,:123],np.asarray(self.image)[:,:123]))
        self.assertLessEqual(r["gradient_bound"],.35)

    def test_camera_yaw_pitch_roll_and_neutral(self):
        np = self.np
        pts = self.open_mouth()
        a, b = np.deg2rad([21., -12.])
        yaw = np.array([[np.cos(a),0,np.sin(a)],[0,1,0],[-np.sin(a),0,np.cos(a)]])
        pitch = np.array([[1,0,0],[0,np.cos(b),-np.sin(b)],[0,np.sin(b),np.cos(b)]])
        model = dict(rotation=(yaw @ pitch).tolist())
        out, r = render_face(self.image,pts,{},face_model=model)
        self.assertEqual(out.tobytes(),self.image.tobytes())
        pose = r["policy"]["orientation"]
        self.assertEqual(pose,dict(source="matrix",yaw_deg=21.,pitch_deg=-12.))
        opts = dict(smile=.85,jaw_width=-.55,chin_lift=.5,lower_lip=.65)
        out,r = render_face(self.image,pts,opts,face_model=model)
        rot = np.array([[0,-1,0],[1,0,0],[0,0,1]])
        lifted,other = render_face(self.image.transpose(Image.Transpose.ROTATE_90),
                [[y,299-x] for x,y in pts],opts,face_model=dict(rotation=(rot@yaw@pitch).tolist()))
        self.assertEqual(other["policy"]["orientation"],pose)
        self.assertLess(abs(np.asarray(lifted,float)-np.rot90(np.asarray(out,float))).mean(),.006)
        _, off = render_face(self.image,pts,dict(opts,pose_balance=0.),face_model=model)
        for key in ("pose","perspective","turn","pitch"):
            self.assertEqual(off["policy"]["effective"][key],0.)

    def test_bad_metadata_and_inconsistent_guides(self):
        np = self.np
        for model in ({},dict(rotation=[[1]]),dict(rotation=np.diag([-1.,1.,1.]).tolist()),
                      dict(rotation=(np.eye(3)*1.1).tolist()),
                      dict(rotation=np.diag([1.,np.nan,1.]).tolist()),
                      dict(rotation=np.eye(3).tolist(),expression={"eyeBlinkLeft":True}),
                      dict(rotation=np.eye(3).tolist(),expression={"mouthSmileLeft":1.1})):
            with self.assertRaises(WorkflowError):
                render_face(self.image,self.guides,{},face_model=model)
        for value in (-.01,1.01,float("inf"),True):
            with self.assertRaises(WorkflowError):
                render_face(self.image,self.guides,dict(teeth_protection=value))
        raw,r=render_face(self.image,self.guides,dict(smile=.65))
        self.assertEqual(r["policy"]["orientation"]["source"],"landmarks_2d")
        rejected,info=render_face(self.image,self.guides,dict(smile=.65),
                face_model=dict(rotation=np.diag([-1.,-1.,1.]).tolist()))
        self.assertEqual(info["policy"]["orientation"]["source"],"inconsistent")
        self.assertEqual(raw.tobytes(),rejected.tobytes())

    def test_mouth_guard_coheres_preserves_expression_and_mask(self):
        np = self.np
        pts = self.open_mouth()
        opts = dict(smile=.95,jaw_width=-.8,chin_lift=.55)
        mask = Image.new("L", self.image.size, 255)
        mask.paste(0,(0,0,105,300))
        model = dict(rotation=np.eye(3).tolist(),expression={"mouthSmileLeft":.93,"mouthSmileRight":.92})
        on,r = render_face(self.image,pts,opts,mask,face_model=model)
        off,b = render_face(self.image,pts,dict(opts,teeth_protection=0.),mask,face_model=model)
        self.assertEqual(b["policy"]["oral_region"]["weight"],0.)
        self.assertGreater(r["policy"]["oral_region"]["weight"],.5)
        self.assertTrue(np.array_equal(np.asarray(on)[:,:105],np.asarray(self.image)[:,:105]))
        self.assertNotEqual(on.tobytes(),off.tobytes())
        _,_,_,p = _frame(np,pts,self.image.size)
        y,x = np.indices((300,300),dtype=np.float32)
        def samples(report):
            u,v=_field(np,(x-150)/60,(y-100)/60,p,report["policy"]["effective"])
            self.assertLess(v[160,129],-.015)
            return np.std(u[158:164,144:157])
        self.assertLess(samples(r),samples(b)*.5)
        self.assertEqual(r["color_sampling_passes"],1)
        self.assertLessEqual(r["gradient_bound"],.35)
        for bad in ("closed","unordered"):
            points = deepcopy(pts)
            if bad == "closed":
                points[14] = points[13]
            else:
                points[318] = points[317]
            _,info=render_face(self.image,points,dict(smile=.65),face_model=model)
            self.assertEqual(info["policy"]["oral_region"]["weight"],0.)

    def test_tension_only_dampens_linked_lid_on_matching_side(self):
        np=self.np
        opts = dict(smile=.8,left_eye_visibility="visible",right_eye_visibility="visible")
        def result(link,blink):
            model=dict(rotation=np.eye(3).tolist(),expression={"eyeBlinkRight":blink})
            return render_face(self.image,self.open_mouth(),dict(opts,expression_link=link),
                               face_model=model)[0]
        self.assertEqual(result(0,1).tobytes(),result(0,0).tobytes())
        base,relaxed,wink=[np.asarray(im,float) for im in (result(0,0),result(1,0),result(1,1))]
        self.assertLess(np.abs(wink-base)[101:112,111:130].sum(),np.abs(relaxed-base)[101:112,111:130].sum())
        self.assertTrue(np.array_equal(wink[101:112,172:189],relaxed[101:112,172:189]))

    def test_automatic_guard_scales_with_jaw_and_allows_manual_override(self):
        def weight(**settings):
            _, report = render_face(self.image,self.open_mouth(),settings)
            zone=report["policy"]["oral_region"]
            self.assertEqual(zone["automatic"],"teeth_protection" not in settings)
            return zone["weight"]
        a=weight(smile=.9)
        b=weight(smile=.9,jaw_width=-.4)
        c=weight(smile=.9,jaw_width=-.8)
        self.assertTrue(0. < a < b < c)
        self.assertEqual(c,weight(smile=.9,teeth_protection=.65))
        self.assertGreater(weight(smile=.9,teeth_protection=1.),c)
        self.assertEqual(weight(upper_lip=.6,lower_lip=.8),0.)

    def test_projected_smile_moves_towards_longer_half_and_mirrors(self):
        np = self.np
        _,_,_,p = _frame(np,self.open_mouth(),self.image.size)
        x,y = np.meshgrid(np.linspace(-.8,.8,161),np.linspace(.65,1.4,101))
        results=[]
        for direction in (-1,1):
            p[13][0] = .175*direction
            controls = dict(smile=.9,chin_lift=0.,jaw_width=-.8,pose=.22*direction,
                            perspective=1.,turn=1.)
            u,v=_field(np,x,y,p,controls)
            baseline,_=_field(np,x,y,p,dict(controls,turn=0.))
            self.assertLess(direction*(u[49,80]-baseline[49,80]),-.005)
            results.append((u,v))
        self.assertTrue(np.allclose(results[0][0],-results[1][0][:,::-1]))
        self.assertTrue(np.allclose(results[0][1],results[1][1][:,::-1]))

    def test_all_new_settings_validate(self):
        for params in (dict(right_eye_size=True),dict(left_eye_visibility="open"),
                       dict(expression_link=float('inf')),dict(lip_protection=1.01),
                       dict(pose_balance=-.1),dict(left_eye_size=None)):
            with self.assertRaises(WorkflowError):
                render_face(self.image,self.guides,params)

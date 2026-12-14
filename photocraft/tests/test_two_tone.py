import unittest
import numpy as np
from natural_shaping.errors import WorkflowError
from natural_shaping.material_patch import _two_tone, validate_material
from natural_shaping.adaptive_patch import _vision


class TwoTone(unittest.TestCase):
    def test_stencil_reuses_local_ink_colour(self):
        cv,_=_vision()
        a=np.full((48,40,3),[20,40,50],dtype=np.float32)
        a[:,25:38]=[209,164,134]
        b=np.full_like(a,35)
        b[:,3:20]=225
        valid=np.ones((48,40),np.float32)
        validate_material("two_tone",None)
        out=_two_tone(a,b,valid,cv,np)
        np.testing.assert_allclose(out[20,7],a[20,35],atol=.01)
        np.testing.assert_allclose(out[20,32],a[20,4],atol=.01)
        self.assertTrue(np.isfinite(out).all())
        with self.assertRaises(WorkflowError):
            _two_tone(a,b,valid*0,cv,np)
        with self.assertRaises(WorkflowError):
            _two_tone(a,b*0,valid,cv,np)
        with self.assertRaises(WorkflowError):
            _two_tone(a*0,b,valid,cv,np)

"""Report boundaries: IPC invitations and arbitrary remote text are not logs."""
import copy
import importlib.util
from pathlib import Path
import unittest

spec=importlib.util.spec_from_file_location('multi_network',Path(__file__).with_name('multi-network-check.py'))
module=importlib.util.module_from_spec(spec);spec.loader.exec_module(module)


class TraceBoundary(unittest.TestCase):
    def setUp(self):
        self.event={'sequence':1,'session':1,'timestampMs':123,'elapsedMs':1,
                    'stage':'connect','outcome':'failed',
                    'detail':{'fault':'timeout','causes':['io'],'osCode':-1}}

    def test_typed_trace_survives_without_raw_network_error_text(self):
        self.assertEqual(module.safe_trace([self.event]),[self.event])

    def test_unknown_fields_and_strings_cannot_enter_the_report(self):
        variants=[]
        event=copy.deepcopy(self.event);event['invitation']='private-control-value';variants.append(event)
        event=copy.deepcopy(self.event);event['detail']['url']='https://private.example/';variants.append(event)
        event=copy.deepcopy(self.event);event['detail']['fault']='arbitrary-private-text';variants.append(event)
        event=copy.deepcopy(self.event);event['stage']='arbitrary-private-text';variants.append(event)
        event=copy.deepcopy(self.event);event['detail']['attempt']='private-control-value';variants.append(event)
        for event in variants:
            with self.subTest(event=event):
                with self.assertRaises(ValueError):module.safe_trace([event])

    def test_trace_size_and_counter_types_are_bounded(self):
        with self.assertRaises(ValueError):module.safe_trace([self.event]*769)
        event=copy.deepcopy(self.event);event['sequence']=True
        with self.assertRaises(ValueError):module.safe_trace([event])


if __name__=='__main__':unittest.main()

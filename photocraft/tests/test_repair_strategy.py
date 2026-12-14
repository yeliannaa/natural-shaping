"""Actual scoped observations, finite methods and repair evidence must agree."""
import tempfile
from pathlib import Path
import unittest
from unittest.mock import patch

from PIL import Image, ImageChops, ImageDraw

from natural_shaping import Project, WorkflowError
from natural_shaping.images import load_image
from natural_shaping.quality import Quality
from natural_shaping.repair_strategy import RepairStrategy
from natural_shaping.treatment import Treatment


class RepairStrategyTests(unittest.TestCase):
    def setUp(self):
        parent = Path(__file__).resolve().parent / '.tmp'
        parent.mkdir(exist_ok=True)
        self.tmp = tempfile.TemporaryDirectory(prefix='repair-strategy-', dir=parent)
        self.root = Path(self.tmp.name)
        image = Image.new('RGB', (128, 160), (58, 72, 90))
        ImageDraw.Draw(image).line((5, 100, 120, 100), fill=(215, 225, 235), width=3)
        self.source = self.root / 'source.png'
        image.save(self.source)
        self.project = Project.create(self.root / 'project', self.source)
        self.base = self.project.status()['current_version']
        self.workflow = Treatment(self.project)
        self.strategy = RepairStrategy(self.project)
        objective = dict(id='face', kind='face', label='Face and cuff test', rect=[20, 20, 70, 70],
            target='Lift the dark face and keep the complete neck hand cloth relationship.',
            acceptance='A visible local improvement with no new seam or changed makeup.',
            linked=[dict(id='linked', kind='body', label='Full face cuff and cloth', rect=[5, 5, 118, 145])],
            protect=[dict(id='makeup', kind='face', label='Fixed makeup texture', rect=[40, 35, 8, 8])])
        self.treatment = self.workflow.treatment_prepare(self.base, 'natural', [objective])['treatment']
        self.workflow.treatment_confirm(self.treatment['id'], self.base)
        first = self.project.checkpoint(self.source, self.base)['version']
        second = self.project.checkpoint(self.source, self.base)['version']
        self.failed = first['id']
        self.comparison = self.workflow.treatment_compare(self.treatment['id'], self.base, [first['id'], second['id']])['comparison']
        self.issue = self.observe(self.comparison, self.failed, self.base, benefit='unchanged')['issue_ids'][0]
        self.project.adopt(self.failed, self.base)

    def tearDown(self):
        self.tmp.cleanup()

    def assert_code(self, code, operation, *args, **kwargs):
        with self.assertRaises(WorkflowError) as error:
            operation(*args, **kwargs)
        self.assertEqual(error.exception.code, code)

    def fields(self, **overrides):
        return dict(comparison_id=self.comparison['id'], version_id=self.failed, objective_id='face',
                    expected_version=self.failed, issue_id=self.issue, reason='insufficient_benefit', **overrides)

    def observe(self, comparison, version, expected, benefit='improved', details='passed'):
        evidence = [item['id'] for item in comparison['evidence'] if item['version_id'] == version]
        observation = dict(version_id=version, objective_id='face', benefit=benefit, details=details,
            benefit_note='Known synthetic tile has the declared local brightness outcome.',
            details_note='The fixed makeup tile and complete cloth line were checked in all required fixture views.',
            evidence_ids=evidence)
        if benefit != 'improved' or details == 'failed':
            observation['issue_rect'] = [20, 20, 70, 70]
        return self.workflow.treatment_record(comparison['id'], expected, [observation], 'synthetic-fixture-review', evidence)

    def prepare(self, **overrides):
        fields = self.fields()
        fields.update(overrides)
        fields.setdefault('strategy_id', 'linked-tone')
        return self.strategy.repair_strategy_prepare(**fields)

    def candidate(self, prepared, delta=25):
        job = self.project._find('jobs', prepared['job']['id'])
        source = load_image(self.project.root / job['input_image']['asset'])
        changed = ImageChops.add(source.convert('RGB'), Image.new('RGB', source.size, (delta, delta, delta)))
        path = self.root / ('candidate-' + str(len(self.project.data['candidates'])) + '.png')
        changed.save(path)
        return self.project.import_candidate(job['id'], path)['candidate']['id']

    def test_options_bind_actual_failure_and_do_not_adopt(self):
        before = self.project.manifest_path.read_bytes()
        options = self.strategy.repair_strategy_options(**self.fields())
        self.assertEqual({item['id'] for item in options['strategies']}, {'linked-tone', 'rebuild-connection'})
        self.assertEqual(options['failure']['root_issue_id'], self.issue)
        self.assertEqual(before, self.project.manifest_path.read_bytes())
        wrong = self.fields(); wrong['version_id'] = self.base
        self.assert_code('treatment_issue_scope', self.strategy.repair_strategy_options, **wrong)

    def test_strategy_requires_explicit_reason_and_matching_method(self):
        wrong = self.fields(); wrong['reason'] = 'auto-detect'
        self.assert_code('invalid_argument', self.strategy.repair_strategy_options, **wrong)
        self.assert_code('invalid_argument', self.prepare, strategy_id='anchor-align')

    def test_prepare_requires_exact_failed_master_without_auto_adoption(self):
        self.project.adopt(self.base, self.failed)
        self.assert_code('issue_version_not_current', self.prepare, expected_version=self.base)
        self.assertEqual(self.project.status()['current_version'], self.base)

    def test_pending_round_exact_retry_reuses_job_and_rejects_changed_method(self):
        prepared = self.prepare()
        again = self.prepare()
        self.assertTrue(again['reused'])
        self.assertEqual(prepared['strategy']['id'], again['strategy']['id'])
        self.assertEqual(len(self.project.data['jobs']), 1)
        self.assert_code('repair_round_pending', self.prepare, strategy_id='rebuild-connection')
        self.assert_code('repair_round_pending', self.prepare, target_size=[64, 64])

    def test_preparation_failure_does_not_commit_half_prepared_round(self):
        before = self.project.manifest_path.read_bytes()
        with patch.object(self.strategy, '_record', side_effect=OSError('simulated final record write failure')):
            with self.assertRaises(OSError):
                self.prepare()
        self.assertEqual(before, self.project.manifest_path.read_bytes())
        self.assertEqual(self.project.status()['jobs'], [])
        self.assertFalse(self.prepare()['reused'])

    def test_native_preview_preserves_mask_makeup_and_exact_replay(self):
        prepared = self.prepare()
        result = self.strategy.repair_strategy_preview(prepared['strategy']['id'], self.failed)
        after = load_image(result['version']['image_path'])
        before = load_image(self.source)
        self.assertEqual(after.crop((40, 35, 48, 43)).tobytes(), before.crop((40, 35, 48, 43)).tobytes())
        self.assertEqual(after.crop((0, 110, 128, 160)).tobytes(), before.crop((0, 110, 128, 160)).tobytes())
        self.assertTrue(self.project.verify(result['version']['id'])['version']['reviews']['technical']['state'] == 'passed')
        self.assertEqual(self.project.status()['current_version'], self.failed)
        self.assertEqual(result['version']['reviews']['training']['state'], 'not_authorized')

    def test_generation_cannot_be_substituted_with_native_tone(self):
        prepared = self.prepare(strategy_id='rebuild-connection')
        self.assert_code('native_recipe_unavailable', self.strategy.repair_strategy_preview, prepared['strategy']['id'], self.failed)

    def test_native_strategy_cannot_hide_a_generated_stage(self):
        prepared = self.prepare()
        candidate = self.candidate(prepared)
        self.assert_code('strategy_method_required', self.strategy.repair_strategy_stage, prepared['strategy']['id'], candidate, self.failed)

    def test_generated_stage_is_job_bound_masked_and_replayable(self):
        prepared = self.prepare(strategy_id='rebuild-connection')
        candidate = self.candidate(prepared)
        result = self.strategy.repair_strategy_stage(prepared['strategy']['id'], candidate, self.failed)
        version = result['version']
        self.assertEqual(version['job_id'], prepared['job']['id'])
        self.assertEqual(load_image(version['image_path']).crop((40, 35, 48, 43)).tobytes(), load_image(self.source).crop((40, 35, 48, 43)).tobytes())
        self.assertEqual(self.project.verify(version['id'])['version']['reviews']['technical']['state'], 'passed')
        other = self.project.prepare_patch([20, 20, 70, 70], self.failed)['job']
        other_candidate = self.project.import_candidate(other['id'], self.project.root / self.project._find('jobs', other['id'])['input_image']['asset'])['candidate']['id']
        self.assert_code('wrong_strategy_candidate', self.strategy.repair_strategy_stage, prepared['strategy']['id'], other_candidate, self.failed)

    def test_result_requires_actual_dual_baseline_recheck_not_success_flag(self):
        prepared = self.prepare()
        sid = prepared['strategy']['id']
        result = self.strategy.repair_strategy_preview(sid, self.failed)
        vid = result['version']['id']
        self.assert_code('repair_evidence_required', self.strategy.repair_strategy_record, sid, vid, self.failed, self.comparison['id'])
        recheck = self.workflow.treatment_recheck(self.comparison['id'], vid, 'face', self.failed, self.issue)['comparison']
        self.assert_code('repair_evidence_required', self.strategy.repair_strategy_record, sid, vid, self.failed, recheck['id'])
        self.observe(recheck, vid, self.failed)
        recorded = self.strategy.repair_strategy_record(sid, vid, self.failed, recheck['id'])
        self.assertEqual(recorded['result']['status'], 'passed')
        self.assertTrue(self.strategy.repair_strategy_record(sid, vid, self.failed, recheck['id'])['idempotent'])
        self.assertEqual(len(self.project.data['repair_strategy_results']), 1)
        self.assertEqual(self.project.status()['current_version'], self.failed)
        for version in self.project.data['versions']:
            self.assertEqual(version['reviews']['user']['state'], 'pending')
            self.assertEqual(version['reviews']['training']['state'], 'not_authorized')

    def test_two_real_failed_rounds_block_method_and_keep_different_route(self):
        comparison, source, issue = self.comparison, self.failed, self.issue
        for _ in range(2):
            prepared = self.strategy.repair_strategy_prepare(comparison['id'], source, 'face', source, issue, 'insufficient_benefit', 'linked-tone')
            staged = self.strategy.repair_strategy_preview(prepared['strategy']['id'], source)
            vid = staged['version']['id']
            recheck = self.workflow.treatment_recheck(comparison['id'], vid, 'face', source, issue)['comparison']
            review = self.observe(recheck, vid, source, benefit='unchanged')
            self.strategy.repair_strategy_record(prepared['strategy']['id'], vid, source, recheck['id'])
            self.project.adopt(vid, source)
            comparison, source, issue = recheck, vid, review['issue_ids'][0]
        fields = dict(comparison_id=comparison['id'], version_id=source, objective_id='face', expected_version=source,
                      issue_id=issue, reason='insufficient_benefit')
        options = self.strategy.repair_strategy_options(**fields)
        self.assertEqual(len(options['history']), 2)
        self.assertTrue(options['stop']['source_revisit_recommended'])
        self.assertEqual(options['stop']['blocked_methods'], ['native_light'])
        self.assert_code('repair_method_exhausted', self.strategy.repair_strategy_prepare, **fields, strategy_id='linked-tone')
        # Re-recording the same actual issue in an ordinary comparison must
        # not reset a repair family's two observed failures.
        fresh = self.workflow.treatment_compare(self.treatment['id'], source, [source, self.failed])['comparison']
        self.observe(fresh, source, source, benefit='unchanged')
        fresh_fields = {**fields, 'comparison_id': fresh['id']}
        fresh_options = self.strategy.repair_strategy_options(**fresh_fields)
        self.assertEqual(fresh_options['failure']['root_issue_id'], self.issue)
        self.assertEqual(fresh_options['stop']['blocked_methods'], ['native_light'])
        self.assert_code('repair_method_exhausted', self.strategy.repair_strategy_prepare, **fresh_fields, strategy_id='linked-tone')
        self.assertEqual(self.strategy.repair_strategy_prepare(**fields, strategy_id='rebuild-connection')['strategy']['method'], 'generation')

    def test_other_composite_on_same_job_cannot_impersonate_native_method(self):
        prepared = self.prepare()
        candidate = self.candidate(prepared)
        wrong = self.project.composite(candidate, prepared['mask']['mask_path'], self.failed)['version']
        recheck = self.workflow.treatment_recheck(self.comparison['id'], wrong['id'], 'face', self.failed, self.issue)['comparison']
        self.observe(recheck, wrong['id'], self.failed, benefit='unchanged')
        self.assert_code('strategy_method_required', self.strategy.repair_strategy_record,
            prepared['strategy']['id'], wrong['id'], self.failed, recheck['id'])
        self.assertEqual(self.project.data['repair_strategy_results'], [])

    def test_cancelled_model_round_releases_pending_without_fabricating_visual_failure(self):
        prepared = self.prepare(strategy_id='rebuild-connection')
        sid = prepared['strategy']['id']
        reason = 'The model returned no candidate; switch to a saved donor.'
        result = self.strategy.repair_strategy_cancel(sid, self.failed, reason)
        self.assertFalse(result['cancellation']['counts_as_visual_failure'])
        self.assertTrue(self.strategy.repair_strategy_cancel(sid, self.failed, reason)['idempotent'])
        self.assertEqual(self.strategy.repair_strategy_options(**self.fields())['history'], [])
        self.assert_code('repair_round_cancelled', self.strategy.repair_strategy_preview, sid, self.failed)
        self.assertFalse(self.prepare()['reused'])
        state = self.strategy.repair_strategy_state(self.failed)
        self.assertEqual(len(state['cancellations']), 1)
        self.assertEqual(state['results'], [])

    def test_already_viewed_failure_cannot_be_cancelled_before_method_accounting(self):
        prepared = self.prepare()
        sid = prepared['strategy']['id']
        output = self.strategy.repair_strategy_preview(sid, self.failed)['version']
        recheck = self.workflow.treatment_recheck(self.comparison['id'], output['id'], 'face', self.failed, self.issue)['comparison']
        self.observe(recheck, output['id'], self.failed, benefit='unchanged')
        self.assert_code('repair_observation_recorded', self.strategy.repair_strategy_cancel,
                         sid, self.failed, 'Attempt to erase an actually observed failed round.')
        result = self.strategy.repair_strategy_record(sid, output['id'], self.failed, recheck['id'])
        self.assertEqual(result['result']['status'], 'failed')
        self.assert_code('repair_round_completed', self.strategy.repair_strategy_cancel,
                         sid, self.failed, 'Already counted observations must remain in history.')

    def test_corrupt_immutable_strategy_is_rejected(self):
        prepared = self.prepare()
        path = self.project.root / 'repair_strategies' / (prepared['strategy']['id'] + '.json')
        path.write_text('{}', encoding='utf-8')
        self.assert_code('integrity_error', self.strategy.repair_strategy_state, self.failed)

    def test_cancel_reprepare_binds_actual_native_output_before_recording(self):
        abandoned = self.prepare()
        old_id = abandoned['strategy']['id']
        old_output = self.strategy.repair_strategy_preview(old_id, self.failed)['version']
        self.strategy.repair_strategy_cancel(old_id, self.failed, 'Discard this unreviewed round before preparing a new one.')
        prepared = self.prepare()
        output = self.strategy.repair_strategy_preview(prepared['strategy']['id'], self.failed)['version']
        recheck = self.workflow.treatment_recheck(self.comparison['id'], output['id'], 'face', self.failed, self.issue)['comparison']
        self.assertEqual(recheck['repair']['repair_id'], prepared['repair']['id'])
        self.assertNotEqual(recheck['repair']['repair_id'], abandoned['repair']['id'])
        self.observe(recheck, output['id'], self.failed, benefit='unchanged')
        recorded = self.strategy.repair_strategy_record(prepared['strategy']['id'], output['id'], self.failed, recheck['id'])
        self.assertEqual(recorded['result']['status'], 'failed')
        self.assertEqual(recorded['result']['strategy_id'], prepared['strategy']['id'])
        self.assert_code('repair_round_cancelled', self.workflow.treatment_recheck,
                         self.comparison['id'], old_output['id'], 'face', self.failed, self.issue)

    def test_recheck_rejects_unrelated_job_even_with_matching_source_and_issue(self):
        self.prepare(strategy_id='rebuild-connection')
        unrelated = self.project.prepare_patch([20, 20, 70, 70], self.failed)['job']
        candidate = self.project.import_candidate(unrelated['id'],
            self.project.root / self.project._find('jobs', unrelated['id'])['input_image']['asset'])['candidate']['id']
        mask_path = self.project.root / self.project._find('jobs', unrelated['id'])['default_mask']['asset']
        output = self.project.composite(candidate, mask_path, self.failed)['version']
        self.assert_code('treatment_repair_required', self.workflow.treatment_recheck,
                         self.comparison['id'], output['id'], 'face', self.failed, self.issue)

    def test_manual_checkpoint_is_rejected_for_ambiguous_repair_rounds(self):
        fields = self.fields()
        fields.pop('reason')
        self.workflow.treatment_repair(**fields)
        self.workflow.treatment_repair(**fields)
        output = self.project.checkpoint(self.source, self.failed)['version']
        self.assert_code('treatment_repair_ambiguous', self.workflow.treatment_recheck,
                         self.comparison['id'], output['id'], 'face', self.failed, self.issue)

    def test_uninspected_rewrite_cannot_erase_prior_actual_failure_for_cancellation(self):
        prepared = self.prepare()
        sid = prepared['strategy']['id']
        output = self.strategy.repair_strategy_preview(sid, self.failed)['version']
        recheck = self.workflow.treatment_recheck(self.comparison['id'], output['id'], 'face', self.failed, self.issue)['comparison']
        self.observe(recheck, output['id'], self.failed, benefit='unchanged')
        self.workflow.treatment_record(recheck['id'], self.failed,
            [dict(version_id=output['id'], objective_id='face', benefit='uninspected', details='uninspected')],
            'reset-fixture-observation', [])
        self.assert_code('repair_observation_recorded', self.strategy.repair_strategy_cancel,
                         sid, self.failed, 'Attempt to hide a prior actual failure by clearing the latest observation.')


if __name__ == '__main__':
    unittest.main()

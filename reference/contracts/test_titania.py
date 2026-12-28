import unittest

if __package__:
    from . import titania
else:
    import titania


def task(name, **changes):
    return {
        "node": {"action": "run-task", "params": {"target": f"titania:{name}"}},
        "status": "passed",
        "allowFailure": False,
        "expectFailure": False,
        **changes,
    }


def report(names=titania.REQUIRED, run_status="completed", **release_changes):
    actions = [
        task(name, **release_changes) if name == "gate-release" else task(name)
        for name in sorted(names)
    ]
    actions.append({"node": {"action": "sync-project"}, "status": "passed"})
    return {"status": run_status, "actions": actions}


def proof(**changes):
    return {"verdict": "pass", "verified": 1, "inputs_sha256": "ab" * 32, **changes}


class TitaniaEvidenceTests(unittest.TestCase):
    def test_complete_run_with_non_task_action(self):
        self.assertEqual(len(titania.REQUIRED), 29)
        self.assertIn("gate-release", titania.REQUIRED)
        self.assertIsNone(titania.validate(report(), [proof(), proof()]))

    def test_missing_release(self):
        with self.assertRaises(ValueError):
            titania.validate(report(titania.REQUIRED - {"gate-release"}), [proof(), proof()])

    def test_release_must_pass_without_failure_exceptions(self):
        for changes in (
            {"status": "skipped"},
            {"status": "cached"},
            {"status": "failed"},
            {"allowFailure": True},
            {"expectFailure": True},
        ):
            with self.subTest(changes=changes), self.assertRaises(ValueError):
                titania.validate(report(**changes), [proof(), proof()])

    def test_failed_run(self):
        with self.assertRaises(ValueError):
            titania.validate(report(run_status="failed"), [proof(), proof()])

    def test_missing_proofs(self):
        for verdicts in ([], [proof()]):
            with self.subTest(count=len(verdicts)), self.assertRaises(ValueError):
                titania.validate(report(), verdicts)

    def test_both_proofs_must_pass_and_verify_something(self):
        for changes in ({"verdict": "deny"}, {"verified": 0}):
            for position in (0, 1):
                verdicts = [proof()]
                verdicts.insert(position, proof(**changes))
                with self.subTest(changes=changes, position=position), self.assertRaises(ValueError):
                    titania.validate(report(), verdicts)


if __name__ == "__main__":
    unittest.main()

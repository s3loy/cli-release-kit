"""The source package and Cargo must agree about the two supported entry points."""

import unittest

from scripts import check_repository as repository


class RepositoryTests(unittest.TestCase):
    def test_tracking_includes_every_engine_input_and_the_release_checks(self):
        sources = {path for path in repository.CHECKOUT_REQUIRED if path.startswith("src/")}
        sources.add("src/new/embedded.css")
        tracked = repository.CHECKOUT_REQUIRED | sources
        self.assertEqual(repository.tracking_errors(tracked, sources), [])
        for path in ("src/new/embedded.css", "src/distribution/report.js",
                     "scripts/run_fixture_tests.py", "tests/test_fixture_environment.py"):
            with self.subTest(path=path):
                self.assertIn(path, repository.tracking_errors(tracked - {path}, sources)[0])
        self.assertIn("src/deleted.rs",
                      repository.tracking_errors(tracked | {"src/deleted.rs"}, sources)[0])
        self.assertTrue(repository.package_errors(repository.PACKAGE_REQUIRED, sources))

    def test_binary_targets_are_exact_and_bound_to_the_right_files(self):
        root = repository.ROOT
        targets = [
            {"name": name, "kind": ["bin"], "src_path": str(root / path)}
            for name, path in (("relship", "src/main.rs"), ("relship-lab", "src/bin/relship-lab.rs"))
        ]
        example = {"name": "linux_release", "kind": ["example"]}

        def errors(entries):
            return repository.binary_errors({"packages": [
                {"manifest_path": str(root / "Cargo.toml"), "targets": [example, *entries]}
            ]})

        self.assertEqual(errors(targets), [])
        self.assertTrue(errors(targets[:1]))
        self.assertTrue(errors([*targets, {**targets[0], "name": "another-command"}]))
        self.assertTrue(errors([targets[0], {**targets[1], "src_path": targets[0]["src_path"]}]))

    def test_source_package_contains_both_commands_and_no_retired_installer(self):
        entries = repository.PACKAGE_REQUIRED | {"tests/test_linux_release.py"}
        self.assertEqual(repository.package_errors(entries), [])
        for name in ("src/main.rs", "src/bin/relship-lab.rs", "src/local_cli.rs",
                     "src/manual_report.rs", "docs/quickstart.zh-CN.md", "docs/distribution.md"):
            with self.subTest(name=name):
                self.assertTrue(repository.package_errors(entries - {name}))
        for name in ("release_kit/cli.py", "pyproject.toml", "src/bin/cli-release-kit-engine.rs",
                     "build/lib/test.py", "scripts/__pycache__/test.pyc", "dist/obsolete.whl"):
            with self.subTest(name=name):
                self.assertTrue(repository.package_errors(entries | {name}))

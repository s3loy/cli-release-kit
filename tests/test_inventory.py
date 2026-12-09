import hashlib
import json
from pathlib import Path
import tempfile
import unittest

from release_kit.inventory import collect


class InventoryCohort(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.inputs = self.root / "private-input"
        self.inputs.mkdir()
        self.output = self.root / "export"
        self.identity = {"repository": "example/sparrow", "source-sha": "a" * 40,
                         "run-id": "123", "run-attempt": "2"}
        self.args = dict(name="sparrow", version="0.4.2", targets=["alpha", "beta"],
                         lock_digest=hashlib.sha256(b"lock").hexdigest(), identity=self.identity)
        self.boms = {}
        for target in self.args["targets"]:
            properties = {"target": target, "lockfile-sha256": self.args["lock_digest"], **self.identity}
            self.boms[target] = {"bomFormat": "CycloneDX", "specVersion": "1.5", "metadata": {
                "component": {"name": "sparrow", "version": "0.4.2"},
                "properties": [{"name": f"sparrow:{k}", "value": v} for k, v in properties.items()]}}
            self.write(target)

    def write(self, target):
        (self.inputs / f"sparrow-{target}.input.cdx.json").write_text(json.dumps(self.boms[target]))

    def test_accepts_different_product_and_target_subset(self):
        names = collect(self.inputs, self.output, **self.args)
        self.assertEqual(set(names), {"sparrow-alpha.cdx.json", "sparrow-beta.cdx.json"})
        for target in self.args["targets"]:
            self.assertEqual((self.output / f"sparrow-{target}.cdx.json").read_bytes(),
                             (self.inputs / f"sparrow-{target}.input.cdx.json").read_bytes())

    def test_every_cohort_property_and_ambiguous_value_rejected_before_export(self):
        properties = self.boms["beta"]["metadata"]["properties"]
        for item in properties:
            original = item["value"]
            item["value"] = "wrong"
            self.write("beta")
            with self.assertRaises(ValueError):
                collect(self.inputs, self.output, **self.args)
            self.assertFalse(self.output.exists())
            item["value"] = original
        properties.append(properties[0].copy())
        self.write("beta")
        with self.assertRaises(ValueError):
            collect(self.inputs, self.output, **self.args)
        self.assertFalse(self.output.exists())

    def test_missing_extra_and_symlink_inputs_rejected(self):
        path = self.inputs / "sparrow-beta.input.cdx.json"
        path.unlink()
        with self.assertRaises(ValueError):
            collect(self.inputs, self.output, **self.args)
        self.write("beta")
        extra = self.inputs / "scratch.txt"
        extra.write_text("leak")
        with self.assertRaises(ValueError):
            collect(self.inputs, self.output, **self.args)
        extra.unlink()
        path.unlink()
        path.symlink_to(self.inputs / "sparrow-alpha.input.cdx.json")
        with self.assertRaises(ValueError):
            collect(self.inputs, self.output, **self.args)

    def test_wrong_product_version_and_duplicate_json_keys_rejected(self):
        for field in ["name", "version"]:
            component = self.boms["beta"]["metadata"]["component"]
            original = component[field]
            component[field] = "wrong"
            self.write("beta")
            with self.assertRaises(ValueError):
                collect(self.inputs, self.output, **self.args)
            component[field] = original
        (self.inputs / "sparrow-beta.input.cdx.json").write_text('{"metadata":{},"metadata":{}}')
        with self.assertRaisesRegex(ValueError, "duplicate JSON key"):
            collect(self.inputs, self.output, **self.args)

    def test_private_and_export_directories_cannot_overlap(self):
        for output in [self.inputs, self.inputs / "child", self.root]:
            with self.assertRaisesRegex(ValueError, "separate"):
                collect(self.inputs, output, **self.args)


if __name__ == "__main__":
    unittest.main()

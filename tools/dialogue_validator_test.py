"""Regression checks for dialogue discovery and undefined BN topic references."""

import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

from dialogue_validator import get_dialogue_from_json

ROOT = Path(__file__).resolve().parents[1]
SCRIPT = ROOT / "tools/dialogue_validator.py"
REFERENCE = ROOT / "tests/data/bn/missing-dialogue-topics.txt"


class DialogueValidator(unittest.TestCase):
    def setUp(self):
        sandbox = tempfile.TemporaryDirectory()
        self.addCleanup(sandbox.cleanup)
        self.root = Path(sandbox.name)

    def run_check(self, *paths, reference=REFERENCE):
        return subprocess.run(
            [sys.executable, SCRIPT, "--check-missing", reference, *paths],
            text=True, capture_output=True,
        )

    def test_root_and_nested_files_are_each_read_once(self):
        """Overlapping roots used to skip direct children and duplicate deeper files."""
        child = self.root / "nested"
        child.mkdir()
        direct = self.root / "root.json"
        direct.write_text('{"type":"npc","chat":"TALK_ONE"}', encoding="utf-8")
        (child / "reply.jsonc").write_text(
            '[// comment\n{"type":"talk_topic","id":"TALK_ONE","text":"//",},]',
            encoding="utf-8",
        )
        rows = get_dialogue_from_json([self.root, child, direct])
        self.assertCountEqual([r["type"] for r in rows], ["npc", "talk_topic"])
        self.assertIn("//", [r.get("text") for r in rows])

    def test_missing_root_is_an_error(self):
        """A typo in the input path must stop the check before comparing topics."""
        result = self.run_check(self.root / "absent")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("Expected a JSON file or directory", result.stderr)

    def test_new_and_resolved_references_are_reported_by_name(self):
        """Compare a reply, an effect and a resolved reference against the real BN list."""
        fixed = REFERENCE.read_text(encoding="utf-8").splitlines()[0]
        row = {"type": "talk_topic", "id": fixed, "responses": [
            {"topic": "TALK_NO_REPLY", "effect": [{"npc_first_topic": "TALK_NO_ENTRY"}]}
        ]}
        (self.root / "test.json").write_text(json.dumps([row]), encoding="utf-8")
        result = self.run_check(ROOT / "data/json", self.root)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("New undefined topics: ['TALK_NO_ENTRY', 'TALK_NO_REPLY']", result.stderr)
        self.assertIn(f"No longer missing: ['{fixed}']", result.stderr)

    def test_a_duplicate_reference_is_invalid(self):
        """Duplicating a known exception must not change the apparent inventory."""
        bad = self.root / "invalid.txt"
        bad.write_text("TALK_DUP\nTALK_DUP\n", encoding="utf-8")
        example = self.root / "topic.json"
        example.write_text("[]", encoding="utf-8")
        result = self.run_check(example, reference=bad)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("unique topic names", result.stderr)


if __name__ == "__main__":
    unittest.main()

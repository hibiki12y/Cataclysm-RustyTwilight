#!/usr/bin/env python3
"""Check the rules of issues.py without a network."""

import datetime
import io
import unittest
from contextlib import redirect_stdout
from types import SimpleNamespace
from unittest.mock import patch

import issues

NOW = datetime.datetime(2026, 12, 29, 12, tzinfo=datetime.timezone.utc)


def comment(body: str, hour: int, who: str = "OWNER") -> dict:
    return {"body": body, "author_association": who, "created_at": f"2026-12-29T{hour:02}:00:00Z"}


def issue(*names: str, who: str = "OWNER", number: int = 1) -> dict:
    return {"number": number, "author_association": who, "labels": [{"name": n} for n in names]}


class Issues(unittest.TestCase):
    def test_links_that_reach_another_project_are_refused(self):
        """GitHub writes a note into the other issue as soon as a link is published, so every way
        to write such a link is tried. Links to files and to our own issues must stay possible."""
        for text in ("cataclysmbn/Cataclysm-BN#12", "https://github.com/cataclysmbn/Cataclysm-BN/issues/12",
                     "see github.com/CleverRaven/Cataclysm-DDA/pull/7", "[x](https://github.com/a/b/discussions/3)"):
            self.assertTrue(issues.problems(text), text)
        for text in ("BN 1234", "#12", "hibiki12y/Cataclysm-RustyTwilight#4", "src/game.cpp:120",
                     "https://github.com/cataclysmbn/Cataclysm-BN/blob/main/src/game.cpp#L12"):
            self.assertEqual(issues.problems(text), [], text)

    def test_private_data_is_refused(self):
        """Findings come from a real computer and a real server. Samples of what the notes of a
        test contain must be stopped, and ordinary game text must pass."""
        for text in ("/home/someone/x.png", "a@b.example", "ghp_" + "a" * 36, "https://play.example.net/",
                     "play.example.net", "192.168.0.4", "http://127.0.0.1:80/?invite=abcdef12", "ping @someone"):
            self.assertTrue(issues.problems(text), text)
        for text in ("http://127.0.0.1:8080/", "/tmp/save.json", "1.64/10.50 L at 08:00:07", "crates/crt/web/app.js",
                     "`@media (min-width: 1081px)`", "v0.210.0", "press d, then 1"):
            self.assertEqual(issues.problems(text), [], text)

    def test_a_finding_needs_its_sections(self):
        """An agent without the notes must be able to repeat the finding. A heading without text
        counts as missing."""
        self.assertEqual(issues.missing("goal", "## Goal\nx\n## Done when\ny\n"), [])
        self.assertEqual(issues.missing("goal", "## Goal\n\n## Done when\ny\n"), ["Goal"])

    def test_the_words_of_a_stranger_are_never_work(self):
        """Anybody can open an issue in a public repository, and forms can add the kind of label.
        Only a state label, which a maintainer has to add, may turn it into work."""
        self.assertEqual(issues.group(issue("bug", who="NONE")), "outside")
        self.assertEqual(issues.group(issue("bug", "P1", who="CONTRIBUTOR")), "outside")
        self.assertEqual(issues.group(issue("bug", "agent:ready", who="NONE")), "agent:ready")
        self.assertEqual(issues.group(issue("bug")), "triage")
        self.assertEqual(issues.group(issue("agent:ready", "needs-human")), "needs-human")

    def test_the_first_fresh_claim_wins(self):
        """Two agents can claim at the same moment. Both must read the same winner from the
        comments. Old claims, released claims and claims of strangers do not count."""
        first, second = comment("<!-- agent-claim a -->", 10), comment("<!-- agent-claim b -->", 10)
        self.assertEqual(issues.holder([first, second], NOW), "a")
        self.assertEqual(issues.holder([comment("<!-- agent-claim old -->", 1), second], NOW), "b")
        self.assertEqual(issues.holder([first, comment("<!-- agent-release -->", 11)], NOW), None)
        self.assertEqual(issues.holder([comment("<!-- agent-claim x -->", 10, "NONE")], NOW), None)

    def test_status_returns_abandoned_work_to_the_queue(self):
        """A working label lasts past the six-hour claim. A newer trusted claim keeps it
        reserved, and only a working label requires a comment lookup."""
        expired = comment("<!-- agent-claim old -->", 6)
        current = comment("<!-- agent-claim new -->", 11)
        with patch.object(issues, "comments_of", return_value=[expired, current]) as read:
            self.assertEqual(issues.queue_state(issue("agent:fixed"), NOW), "agent:fixed")
            self.assertEqual(issues.queue_state(issue("agent:ready"), NOW), "agent:ready")
            self.assertEqual(issues.queue_state(issue(who="NONE"), NOW), "outside")
            read.assert_not_called()
            working = issue("agent:working", number=14)
            self.assertEqual(issues.queue_state(working, NOW), "agent:working")
            read.assert_called_once_with(14)
            read.return_value = [expired, comment("<!-- agent-claim x -->", 11, "NONE")]
            self.assertEqual(issues.queue_state(working, NOW), "agent:ready")
            self.assertEqual(issues.group(working), "agent:working")

    def test_show_and_status_agree_on_an_unclaimed_working_label(self):
        """An interrupted worker can leave the label alone. Both commands should use
        the same queue and show should use its comments just once."""
        abandoned = dict(issue("agent:working"), title="Old task", state="open", body="Details")
        out = io.StringIO()
        with patch.object(issues, "comments_of", return_value=[]) as read, redirect_stdout(out):
            with patch.object(issues, "issues", return_value=[abandoned]):
                issues.cmd_status(None)
            read.assert_called_once_with(1)
            read.reset_mock()
            with patch.object(issues, "api", return_value=abandoned):
                issues.cmd_show(SimpleNamespace(number=1))
            read.assert_called_once_with(1)
        self.assertIn("agent:ready: 1", out.getvalue())
        self.assertIn("state: open agent:ready", out.getvalue())

    def test_a_late_list_does_not_hide_a_duplicate(self):
        """GitHub shows a new issue some seconds late, so two agents can file one finding. The list
        here shows the new issue only on the third read. The older issue must win for both."""
        old = {**issue(number=1), "id": 71, "title": "T", "body": "<!-- finding: x -->"}
        new = {**issue(number=2), "id": 72, "title": "Other", "body": "<!-- finding: x -->"}
        reads, waits = iter([[], [old], [old, new]]), []
        entries = issues.settled(lambda: next(reads), 2, waits.append)
        self.assertEqual(len(waits), 2)
        self.assertEqual(issues.original(entries, "<!-- finding: x -->", "T")["number"], 1)
        with self.assertRaises(SystemExit):
            issues.settled(list, 2, waits.append)

    def test_the_worst_issue_comes_first(self):
        """A round fixes only a few issues, so a crash must not wait behind older, smaller ones.
        Issues of the same severity keep their age order."""
        order = sorted([issue("P3", number=1), issue(number=2), issue("P1", number=9), issue("P1", number=4)], key=issues.rank)
        self.assertEqual([i["number"] for i in order], [4, 9, 1, 2])

    def test_every_label_text_fits(self):
        """GitHub refuses a label description over 100 characters. Every state needs a label."""
        self.assertTrue(all(len(about) <= 100 for _, about in issues.LABELS.values()))
        self.assertTrue(set(issues.STATES) | set(issues.SEVERITIES) <= set(issues.LABELS))


if __name__ == "__main__":
    unittest.main()

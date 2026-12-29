#!/usr/bin/env python3
"""Check how korean_names.py fills the table, without the game data."""

import unittest

from korean_names import merged

TABLE = "# note\nitem\taxe\t도끼\nitem:weapon\tbat\t방망이\n"


class Merged(unittest.TestCase):
    def test_new_rows_keep_the_order_and_older_words(self):
        """The table is sorted by group and text, and its rows were chosen with care. Add rows
        before and after them and one that is known, which must be left to a person."""
        rows = [["item", "", "saw", "톱"], ["buff", "", "Calm", "평온"], ["item", "", "axe", "큰 도끼"]]
        table, unclear = merged(TABLE, rows)
        self.assertEqual(
            table,
            "# note\nbuff\tCalm\t평온\nitem\taxe\t도끼\nitem\tsaw\t톱\nitem:weapon\tbat\t방망이\n",
        )
        self.assertEqual(unclear, [("item", "axe", "큰 도끼")])

    def test_two_meanings_of_one_text_are_not_guessed(self):
        """BN can translate one English word in two ways. Neither may be written by chance, while
        the same translation twice is one row."""
        rows = [["item", "tool", "file", "줄"], ["item", "paper", "file", "서류철"]]
        rows += [["item", "", "saw", "톱"], ["item", "tool", "saw", "톱"]]
        table, unclear = merged(TABLE, rows)
        self.assertNotIn("file", table)
        self.assertEqual(table.count("saw"), 1)
        self.assertEqual(unclear, [("item", "file", "서류철", "줄")])


if __name__ == "__main__":
    unittest.main()

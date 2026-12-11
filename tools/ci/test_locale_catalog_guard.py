from __future__ import annotations

import json
import tempfile
import unittest
from pathlib import Path

from locale_catalog_guard import validate_locale_dir


class LocaleCatalogGuardTests(unittest.TestCase):
    def setUp(self) -> None:
        self.temp = tempfile.TemporaryDirectory()
        self.root = Path(self.temp.name)

    def tearDown(self) -> None:
        self.temp.cleanup()

    def write_json(self, name: str, value: object) -> None:
        (self.root / name).write_text(
            json.dumps(value, ensure_ascii=False),
            encoding="utf-8",
        )

    def write_raw(self, name: str, value: str) -> None:
        (self.root / name).write_text(value, encoding="utf-8")

    def errors(self) -> list[str]:
        return [message for _, message in validate_locale_dir(self.root)]

    def test_valid_catalogs_pass(self) -> None:
        self.write_json("en.json", {"messages": {"hello": "Hello"}})
        self.write_json("fr.json", {"messages": {"hello": "Bonjour"}})

        self.assertEqual(validate_locale_dir(self.root), [])

    def test_valid_json_null_root_is_rejected(self) -> None:
        self.write_json("en.json", {"messages": {"hello": "Hello"}})
        self.write_raw("fr.json", "null")

        errors = self.errors()

        self.assertTrue(any("root must be a JSON object" in error for error in errors))

    def test_missing_messages_object_is_rejected(self) -> None:
        self.write_json("en.json", {"messages": {"hello": "Hello"}})
        self.write_json("fr.json", {"metadata": {"locale": "fr"}})

        self.assertTrue(any("Missing or invalid messages object" in e for e in self.errors()))

    def test_duplicate_message_keys_are_rejected(self) -> None:
        self.write_json("en.json", {"messages": {"hello": "Hello"}})
        self.write_raw(
            "fr.json",
            '{"messages":{"hello":"Bonjour","hello":"Salut"}}',
        )

        self.assertTrue(any("Duplicate key in messages: hello" in e for e in self.errors()))

    def test_replacement_character_in_metadata_is_rejected(self) -> None:
        self.write_json("en.json", {"messages": {"hello": "Hello"}})
        self.write_json(
            "fr.json",
            {"messages": {"hello": "Bonjour"}, "metadata": {"note": "bad\ufffdtext"}},
        )

        self.assertTrue(
            any("U+FFFD replacement character in string value" in e for e in self.errors())
        )

    def test_empty_and_non_string_messages_are_rejected(self) -> None:
        self.write_json("en.json", {"messages": {"hello": "Hello"}})
        self.write_json(
            "fr.json",
            {"messages": {"empty": "  ", "number": 7}},
        )

        errors = self.errors()

        self.assertTrue(any("Empty, whitespace-only or non-string" in e for e in errors))

    def test_word_internal_question_mark_is_rejected_without_english_question_mark(self) -> None:
        self.write_json("en.json", {"messages": {"hello": "Hello world"}})
        self.write_json("fr.json", {"messages": {"hello": "Bon?jour"}})

        self.assertTrue(any("Word-internal ?" in e for e in self.errors()))

    def test_question_mark_heuristic_respects_english_question_mark(self) -> None:
        self.write_json("en.json", {"messages": {"prompt": "Hello?"}})
        self.write_json("fr.json", {"messages": {"prompt": "Bon?jour"}})

        self.assertEqual(self.errors(), [])

    def test_invalid_json_is_reported(self) -> None:
        self.write_raw("en.json", '{"messages":')
        self.assertTrue(any("Invalid JSON" in error for error in self.errors()))


if __name__ == "__main__":
    unittest.main()

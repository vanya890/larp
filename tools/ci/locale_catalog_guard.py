#!/usr/bin/env python3
"""Validate locale catalogs for structure and common encoding corruption."""

from __future__ import annotations

import argparse
import json
from pathlib import Path
from typing import Any, Iterator

REPLACEMENT = "\ufffd"


class Catalog(dict[str, Any]):
    """JSON object that retains duplicate keys discarded by the standard decoder."""

    def __init__(self) -> None:
        super().__init__()
        self.duplicate_keys: list[str] = []


def _object_pairs_hook(pairs: list[tuple[str, Any]]) -> Catalog:
    result = Catalog()
    for key, value in pairs:
        if key in result and key not in result.duplicate_keys:
            result.duplicate_keys.append(key)
        result[key] = value
    return result


def _strings(value: Any) -> Iterator[str]:
    if isinstance(value, str):
        yield value
    elif isinstance(value, dict):
        for nested in value.values():
            yield from _strings(nested)
    elif isinstance(value, list):
        for nested in value:
            yield from _strings(nested)


def validate_locale_dir(root: Path) -> list[tuple[Path, str]]:
    """Return file-scoped validation errors for all JSON catalogs in root."""
    paths = sorted(root.glob("*.json"))
    errors: list[tuple[Path, str]] = []
    catalogs: dict[Path, Any] = {}

    for path in paths:
        try:
            catalogs[path] = json.loads(
                path.read_text(encoding="utf-8"),
                object_pairs_hook=_object_pairs_hook,
            )
        except (OSError, UnicodeError, json.JSONDecodeError) as exc:
            errors.append((path, f"Invalid JSON: {exc}"))

    english: dict[str, Any] = {}
    for path in paths:
        if path.name != "en.json":
            continue
        data = catalogs.get(path)
        if isinstance(data, dict):
            messages = data.get("messages")
            if isinstance(messages, dict):
                english = messages
        break

    for path in paths:
        # A missing entry means parsing failed. A present entry with value None
        # is valid JSON null and must be rejected, not silently skipped.
        if path not in catalogs:
            continue

        data = catalogs[path]
        if not isinstance(data, dict):
            errors.append((path, "Locale catalog root must be a JSON object."))
            continue

        messages = data.get("messages")
        if not isinstance(messages, dict):
            errors.append((path, "Missing or invalid messages object."))
            continue

        for key in getattr(messages, "duplicate_keys", []):
            errors.append((path, f"Duplicate key in messages: {key}"))

        metadata = {name: value for name, value in data.items() if name != "messages"}
        for value in _strings(metadata):
            if REPLACEMENT in value:
                errors.append(
                    (path, f"U+FFFD replacement character in string value: {value!r}")
                )
                break

        for key, value in messages.items():
            if not isinstance(value, str) or not value.strip():
                errors.append(
                    (path, f"Empty, whitespace-only or non-string value for key {key}")
                )
                continue

            if REPLACEMENT in key or REPLACEMENT in value:
                errors.append((path, f"U+FFFD replacement character for key {key}"))
                continue

            # '?' only flags word-internal corruption where English has no '?'.
            english_value = english.get(key)
            if isinstance(english_value, str) and "?" in english_value:
                continue

            for index, char in enumerate(value):
                if (
                    char == "?"
                    and 0 < index < len(value) - 1
                    and value[index - 1].isalnum()
                    and value[index + 1].isalnum()
                ):
                    errors.append(
                        (
                            path,
                            f"Word-internal ? (possible encoding corruption) "
                            f"for key {key}: {value!r}",
                        )
                    )
                    break

    return errors


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Validate locale JSON catalogs and detect common encoding corruption."
    )
    parser.add_argument("--root", type=Path, default=Path("locales"))
    args = parser.parse_args(argv)

    errors = validate_locale_dir(args.root)
    for path, message in errors:
        print(f"::error file={path.as_posix()}::{message}")

    if errors:
        return 1

    print(
        f"All {args.root.as_posix()}/*.json files are valid and free of encoding corruption."
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

import unittest
from pathlib import Path
from tempfile import TemporaryDirectory

if __package__:
    from .check_docs import check_links, heading_anchors, maintained_paths
else:
    from check_docs import check_links, heading_anchors, maintained_paths


class DocumentationLinks(unittest.TestCase):
    def check_document(self, text, targets=()):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            source = root / "source.md"
            source.write_text(text, encoding="utf-8")
            for name, contents in targets:
                (root / name).write_text(contents, encoding="utf-8")
            return check_links(root, [source])

    def test_maintained_docs_are_link_sources_not_just_destinations(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "AGENTS.md").touch()
            guides = [
                "README.md",
                "CONTRIBUTING.md",
                "docs/README.md",
                "docs/guide/README.md",
                "docs/guide/01-tour.md",
                ".agents/skills/example/SKILL.md",
                "examples/README.md",
                "examples/ledger/README.md",
                "editors/README.md",
                "editors/zed-vero/README.md",
                "tests/fixtures/inventory/README.md",
                "tests/specimens/README.md",
                "tests/specimens/fixed-page/README.md",
                "tests/README.md",
            ]
            for name in guides:
                path = root / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text("[stale](#missing)", encoding="utf-8")
            errors, count = check_links(root, maintained_paths(root))
            self.assertEqual(count, len(guides))
            self.assertCountEqual(
                errors, [f"{name}: #missing: missing anchor" for name in guides]
            )

    def test_local_paths_fragments_and_definitions(self):
        errors, count = self.check_document(
            "[topic](other.md#hello-value-1)\n[local](#here)\n"
            "<a id='here'></a>\n[reference]: other.md#hello-value\n",
            [("other.md", "# Hello, `Value`!\n# Hello, `Value`!\n")],
        )
        self.assertEqual(errors, [])
        self.assertEqual(count, 3)

    def test_missing_target_and_anchor_are_distinct(self):
        errors, _ = self.check_document(
            "[file](missing.md) [anchor](present.md#absent)",
            [("present.md", "# Present")],
        )
        self.assertEqual(len(errors), 2)
        self.assertIn("missing target", errors[0])
        self.assertIn("missing anchor", errors[1])

    def test_code_and_external_urls_are_not_local_links(self):
        errors, count = self.check_document(
            "`identity[T](value)`\n`` `f[T](x)` ``\n"
            "```vero\nf[T](x)\n[broken](missing.md)\n```\n"
            "~~~text\n[broken](missing.md)\n~~~\n"
            "[external](https://example.invalid/not-fetched)\n"
        )
        self.assertEqual((errors, count), ([], 0))

    def test_encoded_filename_is_not_a_fragment(self):
        errors, count = self.check_document(
            "[hash](a%23b.md#caf%C3%A9)", [("a#b.md", "# Café")]
        )
        self.assertEqual((errors, count), ([], 1))

    def test_generated_anchors_do_not_collide(self):
        self.assertEqual(
            heading_anchors("# Topic\n# Topic\n# Topic-1\n"),
            {"topic", "topic-1", "topic-1-1"},
        )

    def test_links_cannot_read_outside_repository(self):
        with TemporaryDirectory() as directory:
            outer = Path(directory)
            root = outer / "repo"
            root.mkdir()
            source = root / "source.md"
            source.write_text("[outside](../private.md#secret)", encoding="utf-8")
            (outer / "private.md").write_text("# Secret", encoding="utf-8")
            errors, _ = check_links(root, [source])
            self.assertEqual(
                errors, ["source.md: ../private.md#secret: outside repository"]
            )


if __name__ == "__main__":
    unittest.main()

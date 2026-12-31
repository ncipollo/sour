"""The doctor probe has to import everything that the addon imports."""

import ast
from pathlib import Path

ADDON = Path(__file__).parent.parent


def imports(name):
    tree = ast.parse((ADDON / name).read_text())
    return sorted(ast.dump(node) for node in tree.body if isinstance(node, (ast.Import, ast.ImportFrom)))


def test_probe_imports_what_the_addon_imports():
    assert imports("probe.py") == imports("sour_policy.py")

#!/usr/bin/env python3
import argparse
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path
from urllib.parse import urlsplit, urlunsplit

ROOT = Path(__file__).resolve().parent.parent
MIGRATION_DIR = ROOT / "backend" / "migrations"
DOC_SQL_DIR = ROOT / "docs" / "sql"
OPENAPI_PATH = ROOT / "docs" / "openapi.yaml"
MIGRATIONS = [
    "001_runs.sql",
    "002_local_sources.sql",
    "003_run_execution.sql",
    "004_projects_registry.sql",
    "005_workflows.sql",
    "006_asset_suggestion_input.sql",
    "007_verified_external_evidence.sql",
    "008_execution_external_evidence.sql",
    "009_eval_source_pin.sql",
    "010_change_review.sql",
    "011_engine_release_quality_gate.sql",
    "012_run_design_diff.sql",
    "013_project_role_revocations.sql",
    "014_engine_release_gate_policy.sql",
]
EXPECTED_TABLES = {
    "runs",
    "run_events",
    "local_sources",
    "run_executions",
    "execution_sources",
    "run_findings",
    "finding_evidence",
    "subjects",
    "projects",
    "project_members",
    "project_role_revocations",
    "profiles",
    "profile_versions",
    "knowledge_connections",
    "project_settings",
    "engines",
    "engine_validations",
    "engine_releases",
    "assets",
    "asset_validations",
    "asset_trials",
    "asset_releases",
    "asset_release_dependencies",
    "engine_release_assets",
    "asset_suggestions",
    "request_journal",
    "run_contexts",
    "run_candidates",
    "run_change_reviews",
    "run_process_assessments",
    "threads",
    "messages",
    "message_runs",
    "knowledge_snapshots",
    "run_external_evidence",
    "knowledge_submissions",
    "run_archives",
    "run_review_submissions",
    "market_packages",
    "market_submissions",
    "market_releases",
    "market_release_assets",
    "plugin_grants",
    "plugin_grant_events",
    "engine_release_market_assets",
    "eval_cases",
    "eval_case_versions",
    "eval_runs",
    "eval_run_cases",
    "execution_external_evidence",
    "eval_run_sources",
    "eval_results",
    "user_preferences",
}
EXPECTED_INDEXES = {
    "local_sources_latest",
    "run_evidence_location",
    "one_active_execution",
    "one_open_review_per_archive",
    "one_open_market_submission",
}
EXPECTED_CONSTRAINTS = {
    "run_events_kind_check",
    "run_executions_product_mode_check",
    "engine_release_quality_gate_check",
    "runs_design_diff_source_fkey",
}
EXPECTED_FOREIGN_KEYS = {
    "runs->projects",
    "local_sources->projects",
    "run_executions->engine_releases",
    "project_settings->engine_releases",
    "project_settings->profile_versions",
    "project_settings->knowledge_connections",
    "engine_release_market_assets->plugin_grants",
    "engine_release_market_assets->market_releases",
    "eval_results->eval_run_cases",
    "run_review_submissions->run_archives",
    "market_releases->market_submissions",
    "finding_evidence->run_events",
    "run_findings->run_executions",
    "execution_external_evidence->run_external_evidence",
    "eval_run_sources->local_sources",
}

LEGACY_SEED = """
INSERT INTO runs (project_id, request_id, title, objective)
VALUES ('legacy-a', 'req-1', '受付番号の任意化', '受付番号を任意にした場合の影響'),
       ('legacy-b', 'req-2', '在庫引当の廃止', '在庫引当を廃止した場合の影響');
INSERT INTO run_events (run_id, sequence, kind, text, request_id)
VALUES ((SELECT id FROM runs WHERE project_id = 'legacy-a'), 1, 'run.created', NULL, NULL),
       ((SELECT id FROM runs WHERE project_id = 'legacy-a'), 2, 'run.note_added', '既存のメモ', 'note-1');
INSERT INTO local_sources (project_id, name, content)
VALUES ('legacy-a', '受付.md', E'# 受付\\n受付番号は必須。\\n受付番号が空の場合は、入力者に差し戻す。\\n'),
       ('legacy-a', '受付.md', E'# 受付\\n受付番号は任意。\\n');
INSERT INTO run_events (run_id, sequence, kind, text, request_id, source_id, source_line)
VALUES ((SELECT id FROM runs WHERE project_id = 'legacy-a'), 3, 'run.evidence_added', '受付番号は必須。', NULL,
        (SELECT min(id) FROM local_sources), 2);
"""

PRODUCT_SEED = """
INSERT INTO projects (id, display_name) VALUES ('probe', '検証用'), ('other', '別プロジェクト');
INSERT INTO project_members (project_id, subject_id, role)
VALUES ('probe', 'local-user', 'admin'), ('other', 'local-user', 'reader');
INSERT INTO runs (project_id, request_id, title, objective)
VALUES ('probe', 'req-probe', '検証 Run', '検証の目的');
INSERT INTO assets (project_id, kind, name, draft_json)
VALUES ('probe', 'skill', '受付検証', '{"schema": {}}'::jsonb);
INSERT INTO asset_releases (asset_id, release_no, revision, content_hash, content_json)
VALUES ((SELECT id FROM assets WHERE project_id = 'probe'), 1, 1, 'asset-hash', '{"schema": {}}'::jsonb);
INSERT INTO engines (project_id, name, draft_json)
VALUES ('probe', '標準エンジン', '{"runtime": "codex"}'::jsonb);
INSERT INTO engine_releases (engine_id, release_no, revision, content_hash, content_json, budget_json)
VALUES ((SELECT id FROM engines WHERE project_id = 'probe'), 1, 1, 'engine-hash', '{"runtime": "codex"}'::jsonb, '{"maxSeconds": 60}'::jsonb),
       ((SELECT id FROM engines WHERE project_id = 'probe'), 2, 2, 'engine-hash-2', '{"runtime": "codex"}'::jsonb, '{"maxSeconds": 30}'::jsonb);
INSERT INTO engine_release_assets (release_id, asset_version_id)
VALUES ((SELECT id FROM engine_releases WHERE release_no = 1), (SELECT id FROM asset_releases WHERE release_no = 1));
INSERT INTO market_packages (project_id, name, category, semver, draft_json)
VALUES ('probe', '受付パッケージ', 'skill', '1.0.0', '{"entry": "受付検証"}'::jsonb);
INSERT INTO market_submissions (package_id, revision, content_hash, state, submitted_by, reviewer_id, decided_at)
VALUES ((SELECT id FROM market_packages LIMIT 1), 1, 'market-hash', 'approved', 'local-user', 'local-user', now());
INSERT INTO market_releases (package_id, submission_id, release_no, content_hash, content_json)
VALUES ((SELECT id FROM market_packages LIMIT 1), (SELECT id FROM market_submissions LIMIT 1), 1, 'market-hash', '{"entry": "受付検証"}'::jsonb);
INSERT INTO market_release_assets (market_release_id, asset_version_id)
VALUES ((SELECT id FROM market_releases LIMIT 1), (SELECT id FROM asset_releases LIMIT 1));
INSERT INTO plugin_grants (project_id, market_release_id, state, consent_json, granted_by)
VALUES ('probe', (SELECT id FROM market_releases LIMIT 1), 'enabled', '{"scope": ["read"]}'::jsonb, 'local-user'),
       ('other', (SELECT id FROM market_releases LIMIT 1), 'enabled', '{"scope": ["read"]}'::jsonb, 'local-user');
INSERT INTO engine_release_market_assets (release_id, project_id, grant_id, market_release_id, asset_version_id)
VALUES ((SELECT id FROM engine_releases WHERE release_no = 1), 'probe',
        (SELECT id FROM plugin_grants WHERE project_id = 'probe'),
        (SELECT id FROM market_releases WHERE release_no = 1),
        (SELECT id FROM asset_releases WHERE release_no = 1));
INSERT INTO run_archives (run_id, revision, report_json, content_hash, archived_by)
VALUES ((SELECT id FROM runs WHERE project_id = 'probe'), 1, '{"sections": []}'::jsonb, 'archive-hash', 'local-user');
INSERT INTO run_review_submissions (run_id, archive_id, request_id, reason, state, submitted_by)
VALUES ((SELECT id FROM runs WHERE project_id = 'probe'), (SELECT id FROM run_archives LIMIT 1), 'review-1', '審査をお願いします', 'submitted', 'local-user');
INSERT INTO knowledge_connections (project_id, kind, ref_key, display_name, state)
VALUES ('probe', 'external_kb', 'kb://rules', '業務ルール KB', 'ready');
INSERT INTO knowledge_snapshots (connection_id, snapshot_key)
VALUES ((SELECT id FROM knowledge_connections LIMIT 1), '2026-12-05');
INSERT INTO run_external_evidence (run_id, snapshot_id, locator, excerpt, content_hash)
VALUES ((SELECT id FROM runs WHERE project_id = 'probe'), (SELECT id FROM knowledge_snapshots LIMIT 1), 'kb://rules#1', '受付番号は省略できない。', 'kb-hash');
INSERT INTO eval_cases (project_id, key) VALUES ('probe', 'case-1');
INSERT INTO eval_case_versions (case_id, version_no, objective, expected_json, content_hash)
VALUES ((SELECT id FROM eval_cases LIMIT 1), 1, '受付番号を任意にした場合の影響', '{"impact": ["受付内容の入力"]}'::jsonb, 'eval-hash');
INSERT INTO eval_runs (project_id, baseline_release_id, comparison_release_id, runtime_profile, state)
VALUES ('probe', (SELECT id FROM engine_releases WHERE release_no = 1),
        (SELECT id FROM engine_releases WHERE release_no = 2), 'codex', 'queued');
"""

# RESTRICT violations can be reported as 23001 rather than 23503 on PostgreSQL 18.
RESTRICT_DELETE_SQLSTATE = ("23503:", "23001:")

PROBES = [
    (
        "one_active_execution_per_run",
        """
        INSERT INTO run_executions (run_id, request_id, request_spec_json, status, mode, adapter, adapter_version)
        VALUES ((SELECT id FROM runs WHERE project_id = 'legacy-a'), 'probe-active-1', '{}'::jsonb, 'queued', 'fixture', 'fixture', '1');
        INSERT INTO run_executions (run_id, request_id, request_spec_json, status, mode, adapter, adapter_version)
        VALUES ((SELECT id FROM runs WHERE project_id = 'legacy-a'), 'probe-active-2', '{}'::jsonb, 'running', 'fixture', 'fixture', '1');
        """,
        ["violates unique constraint", "one_active_execution"],
    ),
    (
        "connected_execution_requires_engine_release",
        """
        INSERT INTO run_executions (run_id, request_id, request_spec_json, status, mode, adapter, adapter_version)
        VALUES ((SELECT id FROM runs WHERE project_id = 'legacy-b'), 'probe-connected', '{}'::jsonb, 'queued', 'connected', 'codex', '1');
        """,
        ["violates check constraint", "run_executions_product_mode_check"],
    ),
    (
        "fixture_execution_rejects_engine_release",
        """
        INSERT INTO run_executions (run_id, request_id, request_spec_json, status, mode, adapter, adapter_version, engine_release_id)
        VALUES ((SELECT id FROM runs WHERE project_id = 'legacy-b'), 'probe-fixture-release', '{}'::jsonb, 'queued', 'fixture', 'fixture', '1',
                (SELECT id FROM engine_releases WHERE release_no = 1));
        """,
        ["violates check constraint", "run_executions_product_mode_check"],
    ),
    (
        "run_requires_registered_project",
        """
        INSERT INTO runs (project_id, request_id, title, objective)
        VALUES ('unknown-project', 'probe-unknown', '件名', '目的');
        """,
        ["violates foreign key constraint", "runs_project_fkey"],
    ),
    (
        "source_requires_registered_project",
        """
        INSERT INTO local_sources (project_id, name, content)
        VALUES ('unknown-project', 'unknown.md', 'x');
        """,
        ["violates foreign key constraint", "local_sources_project_fkey"],
    ),
    (
        "engine_release_number_is_unique",
        """
        INSERT INTO engine_releases (engine_id, release_no, revision, content_hash, content_json, budget_json)
        VALUES ((SELECT id FROM engines LIMIT 1), 1, 2, 'engine-hash-2', '{}'::jsonb, '{}'::jsonb);
        """,
        ["violates unique constraint", "engine_releases"],
    ),
    (
        "asset_release_number_is_unique",
        """
        INSERT INTO asset_releases (asset_id, release_no, revision, content_hash, content_json)
        VALUES ((SELECT id FROM assets LIMIT 1), 1, 2, 'asset-hash-2', '{}'::jsonb);
        """,
        ["violates unique constraint", "asset_releases"],
    ),
    (
        "open_review_is_unique_per_archive",
        """
        INSERT INTO run_review_submissions (run_id, archive_id, request_id, reason, state, submitted_by)
        VALUES ((SELECT id FROM runs WHERE project_id = 'probe'), (SELECT id FROM run_archives LIMIT 1), 'review-2', '再申請', 'submitted', 'local-user');
        """,
        ["violates unique constraint", "one_open_review_per_archive"],
    ),
    (
        "open_market_submission_is_unique_per_package",
        """
        INSERT INTO market_submissions (package_id, revision, content_hash, state, submitted_by)
        VALUES ((SELECT id FROM market_packages LIMIT 1), 2, 'market-hash-2', 'submitted', 'local-user');
        """,
        ["violates unique constraint", "one_open_market_submission"],
    ),
    (
        "engine_market_asset_requires_same_project_grant",
        """
        INSERT INTO engine_release_market_assets (release_id, project_id, grant_id, market_release_id, asset_version_id)
        VALUES ((SELECT id FROM engine_releases WHERE release_no = 2), 'other',
                (SELECT id FROM plugin_grants WHERE project_id = 'probe'),
                (SELECT id FROM market_releases WHERE release_no = 1),
                (SELECT id FROM asset_releases WHERE release_no = 1));
        """,
        ["violates foreign key constraint", "engine_release_market_assets"],
    ),
    (
        "published_market_release_is_not_deletable",
        "DELETE FROM market_releases",
        [RESTRICT_DELETE_SQLSTATE, "foreign key constraint", 'on table "plugin_grants"'],
    ),
    (
        "referenced_asset_release_is_not_deletable",
        "DELETE FROM asset_releases",
        [RESTRICT_DELETE_SQLSTATE, "foreign key constraint", 'on table "engine_release_assets"'],
    ),
    (
        "referenced_engine_release_is_not_deletable",
        "DELETE FROM engine_releases",
        [RESTRICT_DELETE_SQLSTATE, "foreign key constraint", 'on table "eval_runs"'],
    ),
    (
        "product_event_requires_payload",
        """
        INSERT INTO run_events (run_id, sequence, kind, request_id, payload_json)
        VALUES ((SELECT id FROM runs WHERE project_id = 'probe'), 900, 'run.archived', 'probe-archived-bad', NULL);
        """,
        ["violates check constraint"],
    ),
    (
        "preference_language_must_be_lowercase_tag",
        """
        INSERT INTO user_preferences (subject_id, language) VALUES ('local-user', 'JA');
        """,
        ["violates check constraint"],
    ),
]

ALLOWED_STATEMENTS = [
    (
        "legacy_event_kind_still_accepted",
        """
        INSERT INTO run_events (run_id, sequence, kind, text, request_id)
        VALUES ((SELECT id FROM runs WHERE project_id = 'probe'), 901, 'run.note_added', '移行後のメモ', 'probe-note');
        """,
    ),
    (
        "product_event_kind_accepted",
        """
        INSERT INTO run_events (run_id, sequence, kind, request_id, payload_json)
        VALUES ((SELECT id FROM runs WHERE project_id = 'probe'), 902, 'run.archived', 'probe-archived', '{"archiveId": 1}'::jsonb);
        """,
    ),
    (
        "external_evidence_is_idempotent_per_locator",
        """
        INSERT INTO run_external_evidence (run_id, snapshot_id, locator, excerpt, content_hash)
        VALUES ((SELECT id FROM runs WHERE project_id = 'probe'), (SELECT id FROM knowledge_snapshots LIMIT 1), 'kb://rules#1', '受付番号は省略できない。', 'kb-hash')
        ON CONFLICT (run_id, snapshot_id, locator) DO NOTHING;
        """,
    ),
    (
        "run_context_pins_engine_release",
        """
        INSERT INTO run_contexts (run_id, project_id, engine_release_id)
        VALUES ((SELECT id FROM runs WHERE project_id = 'probe'), 'probe', (SELECT id FROM engine_releases WHERE release_no = 1));
        """,
    ),
]

LEGACY_COUNTS = {
    "runs": 2,
    "run_events": 3,
    "local_sources": 2,
}


def split_flow(inner):
    parts = []
    current = ""
    quote = None
    for char in inner:
        if quote:
            current += char
            if char == quote:
                quote = None
            continue
        if char in ("'", '"'):
            quote = char
            current += char
            continue
        if char == ",":
            parts.append(current)
            current = ""
            continue
        current += char
    parts.append(current)
    return parts


def parse_scalar(text):
    text = text.strip()
    if text.startswith("[") and text.endswith("]"):
        inner = text[1:-1].strip()
        if not inner:
            return []
        return [parse_scalar(part) for part in split_flow(inner)]
    if len(text) >= 2 and text[0] == text[-1] and text[0] in ("'", '"'):
        return text[1:-1]
    if text in ("", "null", "~"):
        return None
    if text == "true":
        return True
    if text == "false":
        return False
    if re.fullmatch(r"-?\d+", text):
        return int(text)
    return text


def split_key(content):
    if content[:1] in ("'", '"'):
        quote = content[0]
        end = content.find(quote, 1)
        if end == -1:
            return None
        rest = content[end + 1:].strip()
        if not rest.startswith(":"):
            return None
        return content[1:end], rest[1:].strip()
    index = content.find(": ")
    if index == -1:
        if content.endswith(":"):
            return content[:-1].strip(), ""
        return None
    return content[:index].strip(), content[index + 2:].strip()


class SubsetYaml:
    def __init__(self, text):
        self.lines = []
        for raw in text.splitlines():
            if not raw.strip():
                continue
            indent = len(raw) - len(raw.lstrip(" "))
            self.lines.append((indent, raw.strip()))
        self.position = 0

    def peek(self):
        if self.position < len(self.lines):
            return self.lines[self.position]
        return None

    def parse(self):
        first = self.peek()
        if first is None:
            return None
        result = self.parse_value(first[0])
        if self.peek() is not None:
            raise ValueError(f"未解析の行: {self.peek()[1]}")
        return result

    def parse_block(self, marker, indent):
        # Schema checks only need the scalar to consume its indented lines.
        rows = []
        while (line := self.peek()) is not None and line[0] > indent:
            rows.append(line[1])
            self.position += 1
        return (" " if marker.startswith(">") else "\n").join(rows)

    def parse_value(self, indent):
        line = self.peek()
        if line is None or line[0] < indent:
            return None
        if line[1].startswith("- "):
            return self.parse_sequence(line[0])
        if split_key(line[1]) is None:
            self.position += 1
            return parse_scalar(line[1])
        return self.parse_mapping(line[0])

    def parse_sequence(self, indent):
        items = []
        while True:
            line = self.peek()
            if line is None or line[0] != indent or not line[1].startswith("- "):
                break
            content = line[1][2:].strip()
            self.position += 1
            if content == "":
                items.append(self.parse_value(indent + 1))
                continue
            pair = split_key(content)
            if pair is None:
                items.append(parse_scalar(content))
                continue
            key, value = pair
            item = {}
            if value == "":
                nxt = self.peek()
                if nxt is not None and nxt[0] > indent:
                    item[key] = self.parse_value(nxt[0])
                else:
                    item[key] = None
            else:
                item[key] = parse_scalar(value)
            nxt = self.peek()
            if nxt is not None and nxt[0] > indent:
                item.update(self.parse_mapping(nxt[0]))
            items.append(item)
        return items

    def parse_mapping(self, indent):
        result = {}
        while True:
            line = self.peek()
            if line is None or line[0] != indent:
                break
            content = line[1]
            if content.startswith("- "):
                break
            pair = split_key(content)
            if pair is None:
                raise ValueError(f"解析できない行: {content}")
            key, value = pair
            self.position += 1
            if value != "":
                result[key] = self.parse_block(value, indent) if re.fullmatch(r"[|>][+-]?", value) else parse_scalar(value)
                continue
            nxt = self.peek()
            if nxt is None:
                result[key] = None
            elif nxt[0] > indent:
                result[key] = self.parse_value(nxt[0])
            elif nxt[0] == indent and nxt[1].startswith("- "):
                result[key] = self.parse_sequence(indent)
            else:
                result[key] = None
        return result


def load_openapi():
    text = OPENAPI_PATH.read_text(encoding="utf-8")
    try:
        import yaml  # type: ignore
    except ImportError:
        return SubsetYaml(text).parse(), "built-in subset parser"
    return yaml.safe_load(text), "PyYAML"


def collect_refs(node, found):
    if isinstance(node, dict):
        for key, value in node.items():
            if key == "$ref" and isinstance(value, str):
                found.append(value)
            else:
                collect_refs(value, found)
    elif isinstance(node, list):
        for item in node:
            collect_refs(item, found)


def resolve_ref(document, ref):
    if not ref.startswith("#/"):
        return None
    node = document
    for part in ref[2:].split("/"):
        if not isinstance(node, dict) or part not in node:
            return None
        node = node[part]
    return node


def normalize_path(path):
    return re.sub(r"\{[^}]*\}", "{}", path)


def implemented_routes():
    routes = set()
    for source in (ROOT / "backend" / "src").rglob("*.rs"):
        text = source.read_text(encoding="utf-8")
        for match in re.finditer(r"\.route\(\s*\"([^\"]+)\"", text):
            path = match.group(1)
            index = match.end()
            depth = 1
            while index < len(text) and depth > 0:
                if text[index] == "(":
                    depth += 1
                elif text[index] == ")":
                    depth -= 1
                index += 1
            block = text[match.end():index]
            for method in re.findall(r"\b(get|post|put|patch|delete)\s*\(", block):
                routes.add((normalize_path(path), method))
    return routes


class Report:
    def __init__(self):
        self.passed = 0
        self.failures = []

    def ok(self, name):
        self.passed += 1
        print(f"ok    {name}")

    def fail(self, name, detail):
        self.failures.append((name, detail))
        print(f"FAIL  {name}: {detail}")

    def check(self, name, condition, detail=""):
        if condition:
            self.ok(name)
        else:
            self.fail(name, detail or "条件を満たしません")


class Database:
    def __init__(self, psql, url):
        self.psql = psql
        self.url = url

    def run_file(self, path):
        return subprocess.run(
            [self.psql, "-X", "-q", "-v", "ON_ERROR_STOP=1", "-d", self.url, "-f", str(path)],
            capture_output=True,
            text=True,
            env={**os.environ, "PGCONNECT_TIMEOUT": "5"},
        )

    def run(self, sql):
        return subprocess.run(
            [self.psql, "-X", "-q", "-v", "ON_ERROR_STOP=1", "-v", "VERBOSITY=verbose", "-d", self.url, "-c", sql],
            capture_output=True,
            text=True,
            env={**os.environ, "PGCONNECT_TIMEOUT": "5"},
        )

    def scalar(self, sql):
        result = subprocess.run(
            [self.psql, "-X", "-q", "-A", "-t", "-v", "ON_ERROR_STOP=1", "-d", self.url, "-c", sql],
            capture_output=True,
            text=True,
            env={**os.environ, "PGCONNECT_TIMEOUT": "5"},
        )
        if result.returncode != 0:
            return None
        return result.stdout.strip()


def database_url(base, name):
    parts = urlsplit(base)
    return urlunsplit((parts.scheme, parts.netloc, "/" + name, parts.query, parts.fragment))


def check_document_parity(report):
    for name in MIGRATIONS[2:]:
        migration = MIGRATION_DIR / name
        documented = DOC_SQL_DIR / name
        if not migration.exists():
            report.fail(f"migration_present_{name}", "backend/migrations にありません")
            continue
        if not documented.exists():
            report.fail(f"documented_sql_present_{name}", "docs/sql にありません")
            continue
        report.check(
            f"documented_sql_matches_{name}",
            migration.read_bytes() == documented.read_bytes(),
            "docs/sql と backend/migrations の内容が異なります",
        )


def check_openapi(report):
    if not OPENAPI_PATH.exists():
        report.fail("openapi_present", "docs/openapi.yaml がありません")
        return
    try:
        document, parser = load_openapi()
    except Exception as error:
        report.fail("openapi_parses", str(error))
        return
    report.ok(f"openapi_parses ({parser})")
    if not isinstance(document, dict):
        report.fail("openapi_is_mapping", "最上位が写像ではありません")
        return
    report.check("openapi_version", document.get("openapi") == "3.1.0", f"openapi={document.get('openapi')}")
    info = document.get("info") or {}
    report.check("openapi_info", bool(info.get("title")) and bool(info.get("version")), "info が不完全です")
    paths = document.get("paths") or {}
    report.check("openapi_paths", len(paths) > 0, "paths が空です")

    operations = {}
    documented = set()
    for path, item in paths.items():
        if not path.startswith("/"):
            report.fail(f"path_starts_with_slash_{path}", "パスが / で始まりません")
            continue
        declared = {}
        for parameter in (item.get("parameters") or []):
            resolved = resolve_ref(document, parameter["$ref"]) if "$ref" in parameter else parameter
            if isinstance(resolved, dict) and resolved.get("name"):
                declared[resolved["name"]] = resolved
        for method, operation in item.items():
            if method not in ("get", "post", "put", "patch", "delete"):
                continue
            documented.add((normalize_path(path), method))
            if not isinstance(operation, dict):
                report.fail(f"operation_object_{method}_{path}", "操作が写像ではありません")
                continue
            operation_id = operation.get("operationId")
            if not operation_id:
                report.fail(f"operation_id_{method}_{path}", "operationId がありません")
            elif operation_id in operations:
                report.fail(f"operation_id_unique_{operation_id}", f"{operations[operation_id]} と重複します")
            else:
                operations[operation_id] = f"{method.upper()} {path}"
            responses = operation.get("responses") or {}
            retired = operation.get("deprecated") is True and any(str(code) == "410" for code in responses)
            if not retired and not any(str(code).startswith("2") for code in responses):
                report.fail(f"operation_success_{method}_{path}", "2xx または廃止済みの 410 が必要です")
            local = dict(declared)
            for parameter in operation.get("parameters") or []:
                resolved = resolve_ref(document, parameter["$ref"]) if "$ref" in parameter else parameter
                if isinstance(resolved, dict) and resolved.get("name"):
                    local[resolved["name"]] = resolved
            for token in re.findall(r"\{([^}]+)\}", path):
                parameter = local.get(token)
                if parameter is None:
                    report.fail(f"path_parameter_{path}_{token}", "パス引数の定義がありません")
                elif parameter.get("in") != "path" or parameter.get("required") is not True:
                    report.fail(f"path_parameter_required_{path}_{token}", "in: path と required: true が必要です")

    refs = []
    collect_refs(document, refs)
    unresolved = sorted({ref for ref in refs if resolve_ref(document, ref) is None})
    report.check("openapi_refs_resolve", not unresolved, f"未解決: {unresolved}")

    implemented = implemented_routes()
    missing = sorted(implemented - documented)
    report.check("implemented_routes_are_documented", not missing, f"未記載: {missing}")
    print(f"info  実装済み {len(implemented)} 経路、契約 {len(documented)} 経路、未実装の契約 {len(documented - implemented)} 経路")


def check_schema(report, database, label):
    tables = database.scalar(
        "SELECT string_agg(table_name, ',' ORDER BY table_name) FROM information_schema.tables "
        "WHERE table_schema = 'public' AND table_type = 'BASE TABLE'"
    )
    present = set(tables.split(",")) if tables else set()
    missing = sorted(EXPECTED_TABLES - present)
    report.check(f"{label}_tables", not missing, f"不足: {missing}")

    indexes = database.scalar(
        "SELECT string_agg(indexname, ',' ORDER BY indexname) FROM pg_indexes WHERE schemaname = 'public'"
    )
    index_names = set(indexes.split(",")) if indexes else set()
    missing_indexes = sorted(EXPECTED_INDEXES - index_names)
    report.check(f"{label}_indexes", not missing_indexes, f"不足: {missing_indexes}")

    constraints = database.scalar(
        "SELECT string_agg(conname, ',' ORDER BY conname) FROM pg_constraint "
        "WHERE connamespace = 'public'::regnamespace"
    )
    constraint_names = set(constraints.split(",")) if constraints else set()
    missing_constraints = sorted(EXPECTED_CONSTRAINTS - constraint_names)
    report.check(f"{label}_constraints", not missing_constraints, f"不足: {missing_constraints}")

    relationships = database.scalar(
        "SELECT string_agg(c.conrelid::regclass::text || '->' || c.confrelid::regclass::text, ',') "
        "FROM pg_constraint c WHERE c.contype = 'f' AND c.connamespace = 'public'::regnamespace"
    )
    present_relationships = set(relationships.split(",")) if relationships else set()
    missing_relationships = sorted(EXPECTED_FOREIGN_KEYS - present_relationships)
    report.check(f"{label}_foreign_keys", not missing_relationships, f"不足: {missing_relationships}")


def run_probes(report, database):
    for name, sql, expected in PROBES:
        result = database.run(sql)
        stderr = (result.stderr or "").lower()
        if result.returncode == 0:
            report.fail(name, "拒否されるはずの操作が成功しました")
            continue
        missing = [
            token for token in expected
            if not any(marker.lower() in stderr for marker in (token if isinstance(token, tuple) else (token,)))
        ]
        if missing:
            report.fail(name, f"想定した制約違反ではありません: {missing} / {stderr.strip().splitlines()[:1]}")
            continue
        report.ok(name)
    for name, sql in ALLOWED_STATEMENTS:
        result = database.run(sql)
        if result.returncode != 0:
            report.fail(name, (result.stderr or "").strip())
            continue
        report.ok(name)


def check_legacy_preservation(report, database):
    for table, expected in LEGACY_COUNTS.items():
        actual = database.scalar(f"SELECT count(*) FROM {table}")
        report.check(f"legacy_rows_preserved_{table}", actual == str(expected), f"期待 {expected}、実際 {actual}")
    projects = database.scalar("SELECT count(*) FROM projects WHERE id IN ('legacy-a', 'legacy-b')")
    report.check("legacy_projects_registered", projects == "2", f"実際 {projects}")
    members = database.scalar(
        "SELECT count(*) FROM project_members WHERE subject_id = 'local-user' AND role = 'admin' "
        "AND project_id IN ('legacy-a', 'legacy-b')"
    )
    report.check("legacy_projects_have_admin_member", members == "2", f"実際 {members}")
    contexts = database.scalar("SELECT count(*) FROM run_contexts")
    report.check("legacy_runs_have_no_context", contexts == "0", f"実際 {contexts}")
    evidence = database.scalar("SELECT count(*) FROM run_events WHERE kind = 'run.evidence_added'")
    report.check("legacy_evidence_preserved", evidence == "1", f"実際 {evidence}")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument(
        "--database-url",
        default=os.environ.get("MIWATASHI_VERIFY_DATABASE_URL", "postgres://sainm@127.0.0.1:5432/postgres"),
    )
    parser.add_argument("--keep", action="store_true")
    parser.add_argument("--openapi-only", action="store_true", help="DB に接続せず、OpenAPI と SQL 文書を確認する")
    arguments = parser.parse_args()

    if arguments.openapi_only:
        report = Report()
        check_document_parity(report)
        check_openapi(report)
        return int(bool(report.failures))

    psql = os.environ.get("MIWATASHI_PSQL") or shutil.which("psql") or "/opt/homebrew/opt/postgresql@18/bin/psql"
    if not Path(psql).exists():
        print(f"psql が見つかりません: {psql}")
        return 2

    report = Report()
    check_document_parity(report)
    check_openapi(report)

    admin = Database(psql, database_url(arguments.database_url, "postgres"))
    empty_name = "miwatashi_verify_empty"
    legacy_name = "miwatashi_verify_v2"
    for name in (empty_name, legacy_name):
        admin.run(f"DROP DATABASE IF EXISTS {name} WITH (FORCE)")
        created = admin.run(f"CREATE DATABASE {name}")
        if created.returncode != 0:
            report.fail(f"create_{name}", (created.stderr or "").strip())
            print(f"合格 {report.passed} 件、失敗 {len(report.failures)} 件")
            return 1

    empty = Database(psql, database_url(arguments.database_url, empty_name))
    for name in MIGRATIONS:
        result = empty.run_file(MIGRATION_DIR / name)
        report.check(f"empty_apply_{name}", result.returncode == 0, (result.stderr or "").strip())
    check_schema(report, empty, "empty")

    legacy = Database(psql, database_url(arguments.database_url, legacy_name))
    for name in MIGRATIONS[:2]:
        result = legacy.run_file(MIGRATION_DIR / name)
        report.check(f"v2_apply_{name}", result.returncode == 0, (result.stderr or "").strip())
    seeded = legacy.run(LEGACY_SEED)
    report.check("v2_seed_legacy_rows", seeded.returncode == 0, (seeded.stderr or "").strip())
    for name in MIGRATIONS[2:]:
        result = legacy.run_file(MIGRATION_DIR / name)
        report.check(f"v2_apply_{name}", result.returncode == 0, (result.stderr or "").strip())
    check_schema(report, legacy, "v2")
    check_legacy_preservation(report, legacy)
    product = legacy.run(PRODUCT_SEED)
    report.check("v2_seed_product_rows", product.returncode == 0, (product.stderr or "").strip())
    run_probes(report, legacy)

    if not arguments.keep:
        for name in (empty_name, legacy_name):
            admin.run(f"DROP DATABASE IF EXISTS {name} WITH (FORCE)")

    print(f"合格 {report.passed} 件、失敗 {len(report.failures)} 件")
    for name, detail in report.failures:
        print(f"  失敗 {name}: {detail}")
    return 1 if report.failures else 0


if __name__ == "__main__":
    sys.exit(main())

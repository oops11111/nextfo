"""Read-only integrity checks for committed candidate evidence, never clearance."""
import argparse
import copy
import hashlib
import json
from pathlib import Path, PurePosixPath
import re
import unittest
import sys
from urllib.parse import unquote, urlsplit

BASE = "patches/clash-rs/"
AUDIT = BASE + "audit/"
FILES = (
    BASE + "manifest.json", BASE + "tun-rs-git-manifest.json",
    BASE + "2f624526-no-process-rules.patch", BASE + "2f624526-tun-rs-git.patch",
    AUDIT + "windows-x64-selected.json", AUDIT + "windows-x64-tun-git-selected.json",
    AUDIT + "windows-x64-tun-git-material-delta.json",
    AUDIT + "windows-x64-material-availability.json",
)
REV = "8b9148b4891c4b4676c7467d1a265b29b2f42527"
# Fixed source and historical/current observations; this checker never builds or runs the consumer.
REBINDING_SHA256 = "bb10d7afa78b85729a9f375348348a753da924e98072bf3414e41f2ee84e17fb"
VALIDATION_SHA256 = "ff5e4ba2196ac31e248f3737b24240ce63c1755d0ff2a28dcd7f9ae501d41f86"
HISTORICAL_STATIC_VALIDATION_SHA256 = "8222ae2293bf9de3169f6c0d088a519a025ad9d89e0eca9c71a3c4095e5dd306"
TREE_VALIDATION_SHA256 = "dcd53e73961ab839836339f212e0c2364f6dd513f79d3289c96535b4c37df990"
HISTORICAL_VALIDATION_SHA256 = "3281f0a75d59299a9f2ddd642e21863849d445e5687ce01061b1dd9946341ad3"
HISTORICAL_670_VALIDATION_SHA256 = "0fcde7c8f5db3d5d75522b42df6dd0cdf775307a41dfa7578065bc507038c2be"
HISTORICAL_670_REBINDING_SHA256 = "3ddcb27647e847e4780e176bbd3c9afe9bb6174ad98707f73d26e3a5144bf771"
MODIFICATION_NOTICES_SHA256 = "db56040950efee5e4d586e0d83794853774f469312b8f3b45aa70ecf7d9e0985"
FOCUSED_TESTS = {
    "create_retry_fake": {
        "failed": 0,
        "method": "rustc +1.99.1 --test with a temporary pure Rust wrapper including the exact cached Git source and fake closures",
        "passed": 4,
        "source_commit": "8b9148b4891c4b4676c7467d1a265b29b2f42527",
        "source_path": "src/platform/windows/tun/create_retry.rs"
    },
    "date": "2026-12-07",
    "no_process_rules": {
        "cargo_profile_finish": "5m 15s; test cases finished in 0.00s",
        "command": "cargo +1.99.1 test --locked --offline -p clash-rs --test nextfo_no_process_rules --profile detailed-release --no-default-features --features shadowsocks,aws-lc-rs,tun",
        "exit": 0,
        "failed": 0,
        "ignored": 0,
        "passed": 4
    },
    "observed_by": "implementation agent",
    "real_network_wintun_adapter_service_install": False,
    "scope": "focused offline tests only; not the full suite or runtime acceptance",
    "scratch_retained_for_root_review": True,
    "temporary_source_and_target_cleaned": False
}
UPSTREAM = "2f62452678211746348b97e72fee0e78b8dc1b40"
SOURCE = f"git+https://github.com/oops11111/tun-rs.git?rev={REV}#{REV}"
SHA = re.compile(r"[0-9a-f]{64}\Z")
SIDECAR_GRAPH = BASE + "audit/windows-x64-tun-git-selected.json"
SIDECAR_MANIFEST = BASE + "tun-rs-git-manifest.json"
SIDECAR_CROSSWALK = AUDIT + "windows-x64-tun-git-material-crosswalk.json"
SIDECAR_REPORT = "docs/reports/release-r4-sidecar-current-notice-mapping.md"
SIDECAR_ATTRIBUTION = "licenses/sidecar-selected/SOURCE-ATTRIBUTIONS.md"
SIDECAR_ATTRIBUTES = "licenses/sidecar-selected/.gitattributes"


def require(condition, code):
    if not condition:
        raise ValueError(code)


def relative(value):
    require(isinstance(value, str) and value and "\\" not in value and ":" not in value,
            "relative_path")
    require(not value.startswith("/") and all(p not in ("", ".", "..") for p in value.split("/")),
            "relative_path")
    return value


def digest(raw):
    # All referenced records declare canonical UTF-8/LF hashing.
    text = raw.decode("utf-8", errors="strict")
    require(not text.startswith("\ufeff"), "bom")
    return hashlib.sha256(text.replace("\r\n", "\n").encode("utf-8")).hexdigest()


def unique_object(pairs):
    result = {}
    for key, value in pairs:
        require(key not in result, "duplicate_json_key")
        result[key] = value
    return result


def decode(raw):
    return json.loads(raw.decode("utf-8"), object_pairs_hook=unique_object)


def load(root):
    result = {}
    for name in FILES:
        path = root
        for part in PurePosixPath(relative(name)).parts:
            path = path / part
            require(not path.is_symlink() and not (getattr(path.lstat(), "st_file_attributes", 0) & 0x400), "linked_input")
        require(path.is_file(), "missing_input")
        result[name] = path.read_bytes()
    return result


def read_safe(root, name):
    path = root
    for part in PurePosixPath(relative(name)).parts:
        path = path / part
        require(not path.is_symlink() and not (getattr(path.lstat(), "st_file_attributes", 0) & 0x400),
                "sidecar_linked_input")
    require(path.is_file(), "sidecar_missing_input")
    return path.read_bytes()


def sidecar_inputs(root):
    crosswalk = decode(read_safe(root, SIDECAR_CROSSWALK))
    graph_raw = read_safe(root, SIDECAR_GRAPH)
    graph_record = decode(graph_raw)
    manifest_raw = read_safe(root, SIDECAR_MANIFEST)
    manifest = decode(manifest_raw)
    blobs = {}
    for material in crosswalk["material_pool"]:
        for name in [material["repository_path"], *material["other_exact_paths"]]:
            require(name.startswith("licenses/"), "sidecar_pool_path")
            blobs[name] = read_safe(root, name)
    blobs[SIDECAR_ATTRIBUTION] = read_safe(root, SIDECAR_ATTRIBUTION)
    blobs[SIDECAR_ATTRIBUTES] = read_safe(root, SIDECAR_ATTRIBUTES)
    report = read_safe(root, SIDECAR_REPORT)
    pool_dir = root / "licenses/sidecar-selected"
    roster = []
    for path in pool_dir.iterdir():
        require(not path.is_symlink() and not (getattr(path.lstat(), "st_file_attributes", 0) & 0x400),
                "sidecar_linked_input")
        roster.append(path.relative_to(root).as_posix())
    return crosswalk, graph_record, manifest, blobs, report, graph_raw, manifest_raw, roster


def _sidecar_strings(value):
    if isinstance(value, str):
        yield value
    elif isinstance(value, dict):
        for key, child in value.items():
            yield from _sidecar_strings(key)
            yield from _sidecar_strings(child)
    elif isinstance(value, list):
        for child in value:
            yield from _sidecar_strings(child)


def validate_sidecar_data(crosswalk, graph_record, manifest, blobs, report, graph_raw, manifest_raw, roster):
    """Validate material/index consistency only; this is not a permission or release decision."""
    require(crosswalk["schema"] == "nextfo-sidecar-current-source-material-crosswalk-v1",
            "sidecar_schema")
    graph_packages, graph_edges = graph(graph_record)
    scope = crosswalk["scope"]
    require(scope["graph"] == SIDECAR_GRAPH and scope["manifest"] == SIDECAR_MANIFEST and
            scope["target"] == "x86_64-pc-windows-msvc" and
            scope["upstream_commit"] == UPSTREAM and scope["default_features"] is False and
            exact_set(scope["root_features"], "sidecar_root_features") == {"shadowsocks", "aws-lc-rs", "tun"} and
            exact_set(scope["edge_selection"], "sidecar_edge_selection") == {"normal", "build"},
            "sidecar_scope")
    require(scope["identity_count"] == 505 and scope["edge_count"] == len(graph_edges) == 1615,
            "sidecar_graph_counts")
    require(scope["graph_sha256"] == hashlib.sha256(graph_raw).hexdigest(),
            "sidecar_graph_hash")
    require(scope["manifest_sha256"] == hashlib.sha256(manifest_raw).hexdigest(), "sidecar_manifest_hash")
    require(scope["lock_sha256"] == manifest["files"]["Cargo.lock"]["after_sha256"], "sidecar_lock_hash")
    require(scope["recipient_binding"] == "NOT_BOUND" and
            crosswalk["totals"]["recipient_bound_rows"] == 0, "sidecar_recipient_binding")

    rows = crosswalk["packages"]
    require(isinstance(rows, list) and len(rows) == len(graph_packages) == 505, "sidecar_package_count")
    by_id = {}
    for row in rows:
        require(row["package_id"] not in by_id, "sidecar_duplicate_package")
        by_id[row["package_id"]] = row
        require(row["recipient_payload_status"] == "NOT_BOUND", "sidecar_recipient_binding")
        source_package = graph_packages.get(row["package_id"])
        require(source_package is not None and
                (row["name"], row["version"], row["source"], row["checksum_sha256"],
                 row["selected_features"], row["cargo_license_expression"], row["license_file_metadata"]) ==
                (source_package["name"], source_package["version"], source_package["source"],
                 source_package["checksum"], source_package["features"], source_package["license"],
                 source_package["license_file"]), "sidecar_package_identity")
        if row["source"].startswith("registry+"):
            require(row["archive"] == {"bytes": row["archive"]["bytes"],
                    "sha256": row["checksum_sha256"], "matches_lock_checksum": True} and
                    type(row["archive"]["bytes"]) is int and row["archive"]["bytes"] > 0,
                    "sidecar_archive_binding")
        else:
            require(row["archive"] is None, "sidecar_archive_binding")
        require(row["permission_review_status"] in
                {"BOUNDED_REVIEWED", "PARTIAL", "OPEN", "NOT_REVIEWED"}, "sidecar_permission_status")
        if row["permission_review_status"] == "BOUNDED_REVIEWED":
            options = row["selected_license_options"]
            refs = row["selected_materials"]
            require(isinstance(options, list) and options and
                    all(isinstance(option, str) and option for option in options) and
                    len(options) == len(set(options)) and isinstance(refs, list) and refs and
                    all(ref.get("license_option") in options for ref in refs) and
                    set(options) <= {ref.get("license_option") for ref in refs},
                    "sidecar_selected_route")
    require(set(by_id) == set(graph_packages), "sidecar_package_identity")
    require(crosswalk["totals"]["registry_archive_identities"] ==
            sum(row["source"].startswith("registry+") for row in rows) and
            crosswalk["totals"]["git_source_identities"] ==
            sum(row["source"].startswith("git+") for row in rows) and
            crosswalk["totals"]["workspace_source_identities"] ==
            sum(row["source"] == "fixed-upstream-workspace" for row in rows),
            "sidecar_source_identity_counts")
    counts = {status: sum(row["permission_review_status"] == status for row in rows)
              for status in ("BOUNDED_REVIEWED", "PARTIAL", "OPEN", "NOT_REVIEWED")}
    require(crosswalk["totals"]["permission_status_counts"] == counts, "sidecar_status_counts")
    require(crosswalk["totals"]["source_material_occurrences"] ==
            sum(len(row["source_materials"]) for row in rows), "sidecar_source_count")

    pool = crosswalk["material_pool"]
    pool_by_hash = {}
    pool_paths = set()
    new_count = reused_count = byte_total = 0
    for item in pool:
        require(set(item) == {"sha256", "bytes", "repository_path", "other_exact_paths", "storage"},
                "sidecar_pool_fields")
        h = item["sha256"]
        require(isinstance(h, str) and SHA.fullmatch(h) and h not in pool_by_hash,
                "sidecar_pool_hash")
        require(isinstance(item["bytes"], int) and item["bytes"] > 0, "sidecar_pool_length")
        require(item["storage"] in {"new-byte-preserving-copy", "reused-exact-repository-bytes"},
                "sidecar_pool_storage")
        names = [item["repository_path"], *item["other_exact_paths"]]
        require(isinstance(item["other_exact_paths"], list), "sidecar_pool_paths")
        for name in names:
            relative(name)
            require(name.startswith("licenses/"), "sidecar_pool_path")
            require(name not in pool_paths and name in blobs, "sidecar_pool_path")
            raw = blobs[name]
            require(len(raw) == item["bytes"] and hashlib.sha256(raw).hexdigest() == h,
                    "sidecar_pool_bytes")
            pool_paths.add(name)
        pool_by_hash[h] = item
        byte_total += item["bytes"]
        if item["storage"] == "new-byte-preserving-copy": new_count += 1
        else: reused_count += 1
    require(crosswalk["totals"]["pool"] == {
        "unique_material_bodies": len(pool), "unique_material_bytes": byte_total,
        "new_copies": new_count, "reused_exact_repository_materials": reused_count,
    }, "sidecar_pool_totals")

    def verify_reference(ref):
        require(isinstance(ref, dict), "sidecar_material_reference")
        relative(ref["material_path"])
        material = pool_by_hash.get(ref["sha256"])
        require(material is not None and ref.get("bytes", material["bytes"]) == material["bytes"] and
                ref["material_path"] in {material["repository_path"], *material["other_exact_paths"]},
                "sidecar_material_reference")
    for row in rows:
        for ref in row["source_materials"]:
            verify_reference(ref)
        for ref in row["selected_materials"]:
            verify_reference(ref)
        for additional in row.get("additional_source_evidence", []):
            material_path = additional.get("data_terms_material")
            if material_path:
                relative(material_path)
                require(any(material_path in {p["repository_path"], *p["other_exact_paths"]}
                            for p in pool), "sidecar_additional_material")
    attribution = crosswalk.get("source_attribution_documents")
    require(isinstance(attribution, list) and len(attribution) == 1 and
            isinstance(attribution[0], dict), "sidecar_attribution_shape")
    require(attribution == [{"path": SIDECAR_ATTRIBUTION,
            "bytes": len(blobs[SIDECAR_ATTRIBUTION]),
            "sha256": hashlib.sha256(blobs[SIDECAR_ATTRIBUTION]).hexdigest(),
            "scope": attribution[0]["scope"]}], "sidecar_attribution_hash")
    expected_sidecar_files = {item["repository_path"] for item in pool
                              if item["storage"] == "new-byte-preserving-copy"}
    expected_sidecar_files.update({SIDECAR_ATTRIBUTION, SIDECAR_ATTRIBUTES})
    require(set(roster) == expected_sidecar_files and
            blobs[SIDECAR_ATTRIBUTES] == b"* -text\n*.gitattributes text eol=lf\n",
            "sidecar_collection_roster")
    report_text = report.decode("utf-8")
    attribution_text = blobs[SIDECAR_ATTRIBUTION].decode("utf-8")
    require("NOT_BOUND" in report_text and "not a final NOTICE" in report_text,
            "sidecar_report_boundary")
    all_strings = list(_sidecar_strings(crosswalk)) + [report_text, attribution_text]
    require(not any(re.search(r"(?i)(?:^|[\s\"'=])[a-z]:[\\/]|\\.codex[\\/]|appdata[\\\\/]", s)
                    for s in all_strings), "sidecar_private_path")
    return {"packages": len(rows), "edges": len(graph_edges), "materials": len(pool),
            "material_bytes": byte_total, "source_material_occurrences": crosswalk["totals"]["source_material_occurrences"],
            "recipient_binding": "NOT_BOUND", "result": "DATA_CONSISTENT_NOT_CLEARANCE"}


def run_sidecar_tests(inputs):
    original = inputs

    def mutated(edit):
        crosswalk, graph_record, manifest, blobs, report, graph_raw, manifest_raw, roster = copy.deepcopy(original)
        edit(crosswalk, graph_record, manifest, blobs, report, roster)
        return validate_sidecar_data(crosswalk, graph_record, manifest, blobs, report, graph_raw, manifest_raw, roster)

    class SidecarFixtures(unittest.TestCase):
        def test_current_crosswalk_data_consistent(self):
            self.assertEqual(validate_sidecar_data(*original)["result"], "DATA_CONSISTENT_NOT_CLEARANCE")

        def test_missing_package_row(self):
            with self.assertRaisesRegex(ValueError, "sidecar_package_count"):
                mutated(lambda c, *_: c["packages"].pop())

        def test_feature_set_must_match_graph(self):
            with self.assertRaisesRegex(ValueError, "sidecar_package_identity"):
                mutated(lambda c, *_: c["packages"][0]["selected_features"].append("unexpected"))

        def test_changed_raw_material_is_rejected(self):
            item = original[0]["material_pool"][0]
            path = item["repository_path"]
            with self.assertRaisesRegex(ValueError, "sidecar_pool_bytes"):
                mutated(lambda _c, _g, _m, b, _r, _roster: b.__setitem__(path, b[path] + b"x"))

        def test_row_material_reference_must_resolve(self):
            with self.assertRaisesRegex(ValueError, "sidecar_material_reference"):
                mutated(lambda c, *_: c["packages"][0]["source_materials"][0].__setitem__(
                    "material_path", "licenses/sidecar-selected/other-body"))

        def test_unsafe_pool_path_is_rejected(self):
            with self.assertRaisesRegex(ValueError, "relative_path"):
                mutated(lambda c, *_: c["material_pool"][0].__setitem__("repository_path", "../outside"))

        def test_recipient_claim_is_rejected(self):
            with self.assertRaisesRegex(ValueError, "sidecar_recipient_binding"):
                mutated(lambda c, *_: c["packages"][0].__setitem__("recipient_payload_status", "BOUND"))

        def test_unreferenced_pool_removal_is_rejected(self):
            with self.assertRaisesRegex(ValueError, "sidecar_pool_totals"):
                mutated(lambda c, *_: c["material_pool"].pop())

        def test_status_totals_must_match_rows(self):
            with self.assertRaisesRegex(ValueError, "sidecar_status_counts"):
                mutated(lambda c, *_: c["totals"]["permission_status_counts"].__setitem__("PARTIAL", 1))

        def test_unlisted_collection_file_is_rejected(self):
            with self.assertRaisesRegex(ValueError, "sidecar_collection_roster"):
                mutated(lambda _c, _g, _m, _b, _r, roster: roster.append(
                    "licenses/sidecar-selected/unlisted"))

        def test_bounded_row_requires_selected_full_text(self):
            with self.assertRaisesRegex(ValueError, "sidecar_selected_route"):
                mutated(lambda c, *_: c["packages"][0].__setitem__("selected_materials", []))

        def test_missing_attribution_record_is_rejected(self):
            with self.assertRaisesRegex(ValueError, "sidecar_attribution_shape"):
                mutated(lambda c, *_: c.__setitem__("source_attribution_documents", []))

    suite = unittest.defaultTestLoader.loadTestsFromTestCase(SidecarFixtures)
    result = unittest.TextTestRunner(verbosity=1).run(suite)
    require(result.wasSuccessful(), "sidecar_fixture_failure")


def exact_set(values, code):
    require(isinstance(values, list) and all(isinstance(x, str) and x for x in values), code)
    require(len(values) == len(set(values)), code)
    return set(values)


def graph(record):
    require(record["package_count"] == 505 and len(record["packages"]) == 505, "package_count")
    require(record["edge_count"] == 1615 and len(record["edges"]) == 1615, "edge_count")
    require(record["upstream_commit"] == UPSTREAM and record["target"] == "x86_64-pc-windows-msvc",
            "graph_selection")
    require(record["default_features"] is False and
            exact_set(record["root_features"], "root_features") == {"shadowsocks", "aws-lc-rs", "tun"}
            and exact_set(record["edge_selection"], "edge_selection") == {"normal", "build"},
            "graph_selection")
    packages = {}
    for p in record["packages"]:
        require(set(p) == {"checksum", "features", "license", "license_file", "name",
                           "package_id", "source", "version"}, "package_fields")
        require(all(isinstance(p[k], str) and p[k] for k in ("name", "version", "package_id", "source")),
                "package_identity")
        require(p["package_id"] not in packages, "duplicate_package")
        require(p["name"] != "sock2proc", "process_dependency")
        exact_set(p["features"], "package_features")
        if p["license_file"] is not None:
            relative(p["license_file"])
        require(p["license"] is None or isinstance(p["license"], str), "license_field")
        if p["source"] == "registry+https://github.com/rust-lang/crates.io-index":
            require(isinstance(p["checksum"], str) and SHA.fullmatch(p["checksum"]), "registry_checksum")
            expected = p["source"] + "#" + p["name"] + "@" + p["version"]
        elif p["source"] == "fixed-upstream-workspace":
            require(p["checksum"] is None, "workspace_checksum")
            expected = "workspace:" + p["name"] + "@" + p["version"]
        else:
            require(re.fullmatch(r"git\+https://github\.com/[^\s?#]+(?:\?[^\s#]+)?#[0-9a-f]{40}", p["source"]),
                    "git_source")
            require(p["checksum"] is None, "git_checksum")
            prefix, suffix = p["package_id"].rsplit("#", 1)
            require(unquote(prefix) == unquote(p["source"].rsplit("#", 1)[0]), "package_identity")
            repository_name = urlsplit(prefix[4:]).path.rsplit("/", 1)[-1].removesuffix(".git")
            require(suffix == p["name"] + "@" + p["version"] or
                    (repository_name == p["name"] and suffix == p["version"]), "package_identity")
            expected = p["package_id"]
        require(p["package_id"] == expected, "package_identity")
        packages[p["package_id"]] = p
    edges = set()
    for e in record["edges"]:
        require(set(e) == {"from", "kinds", "to"}, "edge_fields")
        require(e["from"] in packages and e["to"] in packages, "open_endpoint")
        kinds = exact_set(e["kinds"], "edge_kinds")
        require(kinds and kinds <= {"normal", "build"}, "edge_kinds")
        key = (e["from"], e["to"], tuple(sorted(kinds)))
        require(key not in edges, "duplicate_edge")
        edges.add(key)
    return packages, edges


def record_digest(record):
    return hashlib.sha256(json.dumps(record, sort_keys=True, separators=(",", ":")).encode()).hexdigest()


def validate(raw):
    require(set(raw) == set(FILES), "input_roster")
    hashes = {name: digest(value) for name, value in raw.items()}
    main = decode(raw[FILES[0]])
    consumer = decode(raw[FILES[1]])
    prior = decode(raw[FILES[4]])
    selected = decode(raw[FILES[5]])
    delta = decode(raw[FILES[6]])
    # Parse inventory too; a matching opaque hash is not enough for malformed JSON.
    decode(raw[FILES[7]])
    candidate = main["tun_rs_git_consumer_candidate"]
    require(candidate["status"] ==
            "isolated-locked-offline-built-candidate-focused-tests-passed-not-product-integrated-not-release-cleared",
            "parent_candidate_boundary")
    require(candidate["current_validation"] ==
            "Implementation agent observed exact merged notice-follow-up revision: isolated locked fetch, offline metadata/tree, 4 no-process + 4 retry fake tests and detailed-release build PASS; executable not run/installed; no product integration or release clearance",
            "parent_validation")
    require(relative(candidate["manifest"]) == "tun-rs-git-manifest.json" and
            candidate["manifest_sha256"] == hashes[FILES[1]], "consumer_hash")
    require(main["upstream_commit"] == consumer["upstream_commit"] == UPSTREAM, "upstream")
    require(main["default_features"] is False and
            exact_set(main["features"], "root_features") == {"shadowsocks", "aws-lc-rs", "tun"}, "recipe_features")
    require(relative(main["patch"]) == "2f624526-no-process-rules.patch" and
            main["patch_sha256"] == hashes[FILES[2]], "prior_patch_hash")
    require(consumer["schema"] == "nextfo-clash-tun-git-consumer-v1" and
            consumer["status"] == "candidate-not-integrated-not-release-cleared", "candidate_boundary")
    require(relative(consumer["patch"]) == "2f624526-tun-rs-git.patch" and
            consumer["patch_sha256"] == hashes[FILES[3]], "consumer_patch_hash")
    require(relative(consumer["requires_prior_manifest"]) == "manifest.json" and
            relative(consumer["requires_prior_patch"]) == main["patch"], "prior_reference")
    require(relative(consumer["graph"]) == "audit/windows-x64-tun-git-selected.json" and
            consumer["graph_sha256"] == hashes[FILES[5]], "graph_hash")
    require(consumer["tun_rs_git_source"] == SOURCE and consumer["tun_rs_version"] == "2.8.16",
            "fixed_source")
    require(set(consumer["files"]) == {"Cargo.lock", "Cargo.toml"}, "consumer_files")
    for name, entry in consumer["files"].items():
        relative(name)
        require(set(entry) == {"before_sha256", "after_sha256"} and
                all(isinstance(v, str) and SHA.fullmatch(v) for v in entry.values()), "file_hash")
    require(consumer["files"]["Cargo.lock"]["before_sha256"] == main["files"]["Cargo.lock"]["after_sha256"]
            == prior["patched_lock_sha256"] and
            consumer["files"]["Cargo.lock"]["after_sha256"] == selected["patched_lock_sha256"], "lock_chain")
    require(prior["schema"] == "nextfo-patched-sidecar-selected-graph-v1" and
            prior["patch_sha256"] == hashes[FILES[2]] and
            selected["schema"] == "nextfo-patched-sidecar-selected-v2-tun-git" and
            selected["consumer_patch_sha256"] == hashes[FILES[3]], "graph_patch_chain")
    require(selected["comparison_to_prior"]["prior_graph_sha256"] == hashes[FILES[4]], "prior_graph_hash")
    require(record_digest(consumer["source_rebinding"]) == REBINDING_SHA256 and
            consumer["source_rebinding"] == selected["revision_rebinding"], "static_rebinding")
    validation = consumer["validation"]
    require(record_digest(validation) == VALIDATION_SHA256, "local_validation")
    require(record_digest(consumer["historical_670_static_validation"]) ==
            HISTORICAL_STATIC_VALIDATION_SHA256 and
            validation["historical_blocker"] == consumer["historical_670_static_validation"]["blocker"],
            "historical_static_validation")
    require(validation["kind"] == "isolated_locked_offline_consumer_validation" and
            validation["cargo_locked_offline"] == "RESOLVED" and
            validation["fetch"]["exit"] == validation["tree"]["exit"] == validation["build_exit"] == 0 and
            validation["build"] == "PASS" and validation["tests"] == "FOCUSED_PASS_NOT_FULL_SUITE" and
            validation["local_cache_specific"] is True and
            "isolated_cargo_home_and_target" not in validation and
            validation["cargo_home_scope"] == "isolated-public-cache-copy-no-user-config" and
            validation["target_scope"] == "isolated-scratch-target" and
            validation["product_integrated"] is False and
            validation["release_status"] == "NOT_RELEASE_CLEARED" and
            validation["new_executable"] == {
                "bytes": 29773824,
                "sha256": "3285be2a097a08a629c4ecf3272ce33ac7a9693babe94ca1334e916e47cb1d6b",
                "executed": False, "installed": False,
            } and validation["tun_rs_git_source"] == SOURCE and
            validation["patched_lock_sha256"] == selected["patched_lock_sha256"],
            "local_validation")
    require(validation["focused_tests"] == FOCUSED_TESTS, "focused_tests")
    require(record_digest(consumer["historical_670_validation"]) == HISTORICAL_670_VALIDATION_SHA256,
            "historical_670_validation")
    require(record_digest(consumer["historical_670_source_rebinding"]) == HISTORICAL_670_REBINDING_SHA256,
            "historical_670_rebinding")
    require(selected["historical_670_cargo_tree_validation"] == consumer["historical_670_validation"]["tree"],
            "historical_670_tree")

    require(record_digest(consumer["historical_validation"]) == HISTORICAL_VALIDATION_SHA256,
            "historical_validation")
    tree_validation = selected["current_cargo_tree_validation"]
    require(selected["resolution_status"] == "CARGO_LOCKED_OFFLINE_TREE_RESOLVED" and
            tree_validation == validation["tree"] and
            record_digest(tree_validation) == TREE_VALIDATION_SHA256 and
            tree_validation["full_metadata_graph_regenerated"] is True and
            tree_validation["metadata_exported"] is True and
            tree_validation["metadata_node_features_used"] is False and
            tree_validation["selected_graph_regenerated_from_locked_offline_tree"] is True and
            tree_validation["identity_ambiguities"] == 0 and
            tree_validation["local_cache_specific"] is True and
            tree_validation["cargo_home_scope"] == "isolated-public-cache-copy-no-user-config" and
            tree_validation["target_scope"] == "isolated-scratch-target" and
            tree_validation["exit"] == 0 and tree_validation["stdout_lines"] == 1635 and
            selected["historical_cargo_version"] == "1.99.1" and
            "locked/offline" in selected["selection"].lower() and
            selected["historical_selection"].startswith("cargo tree --locked --offline"),
            "graph_validation_status")
    before, before_edges = graph(prior)
    after, after_edges = graph(selected)
    old = [p for p in before.values() if p["name"] == "tun-rs"]
    new = [p for p in after.values() if p["name"] == "tun-rs"]
    require(len(old) == len(new) == 1 and old[0]["version"] == new[0]["version"] == "2.8.16",
            "tun_identity")
    old, new = old[0], new[0]
    require(old["source"] == "registry+https://github.com/rust-lang/crates.io-index" and
            new["source"] == SOURCE and new["checksum"] is None, "tun_identity")
    remap = {old["package_id"]: new["package_id"]}
    require({remap.get(k, k) for k in before} == set(after), "package_remap")
    changes = []
    for key, p in before.items():
        q = after[remap.get(key, key)]
        fields = {}
        for field in p:
            a, b = p[field], q[field]
            same = set(a) == set(b) if field == "features" else a == b
            if not same:
                fields[field] = {"before": a, "after": b}
        if fields:
            changes.append({"name": p["name"], "version": p["version"], "changes": fields})
        if p is old:
            require(set(fields) == {"checksum", "package_id", "source"}, "tun_changes")
        elif p["name"] == "windows-sys" and p["version"] == "0.61.2":
            require(set(fields) == {"features"} and
                    set(p["features"]) - set(q["features"]) == {"Win32_Devices_Properties"} and
                    not set(q["features"]) - set(p["features"]), "feature_delta")
        else:
            require(not fields, "unexpected_package_delta")
    reported = selected["comparison_to_prior"]
    def normalized_changes(entries):
        entries = copy.deepcopy(entries)
        for entry in entries:
            features = entry["changes"].get("features")
            if features is not None:
                features["before"] = sorted(exact_set(features["before"], "reported_features"))
                features["after"] = sorted(exact_set(features["after"], "reported_features"))
        return sorted(entries, key=lambda x: (x["name"], x["version"]))
    require(reported["package_versions_unchanged"] is True and
            normalized_changes(changes) == normalized_changes(reported["changes"]), "reported_delta")
    require({(remap.get(a, a), remap.get(b, b), k) for a, b, k in before_edges} == after_edges, "edge_delta")
    require(delta["schema"] == "nextfo-tun-git-material-delta-v1" and
            relative(delta["selected_graph"]) == "windows-x64-tun-git-selected.json" and
            delta["selected_graph_sha256"] == hashes[FILES[5]] and
            relative(delta["prior_inventory"]) == "windows-x64-material-availability.json" and
            delta["prior_inventory_sha256"] == hashes[FILES[7]], "material_chain")
    require(delta["package_count"] == 505 and delta["unchanged_other_package_identities"] == 504,
            "material_count")
    material = delta["changed_package"]
    require(material["name"] == new["name"] and material["version"] == new["version"] and
            material["source"] == new["source"] and material["checksum"] is None and
            material["identity"]["git_commit"] == REV and material["manifest_license"] == new["license"],
            "material_identity")
    require(material["status"] == "fixed_git_materials_present_not_release_cleared", "material_boundary")
    require(material["identity"]["git_tree"] == "21ad9227898f4e060f9175f261862553e14e168c" and
            material["identity"]["revision_rebinding"] == consumer["source_rebinding"] and
            material["identity"]["historical_checkout_verification"] == {
                "git_commit": "796bc563fb94b683763189f91d03d4db76749a6c",
                "tracked_files_verified_against_git_blobs": 82,
            }, "material_tree")
    require(relative(material["added_source"]) == "src/platform/windows/tun/create_retry.rs" and
            exact_set(material["removed_sources"], "removed_sources") == {
                "src/platform/windows/tun/adapter.rs", "src/platform/windows/tun/adapter_win7.rs"},
            "material_sources")
    for path in material["removed_sources"]:
        relative(path)
    require(len(material["materials"]) == 1, "material_roster")
    seen = set()
    for m in material["materials"]:
        require(set(m) == {"git_blob", "git_blob_content_sha256", "path", "raw_checkout_bytes",
                           "raw_checkout_sha256", "scope"}, "material_fields")
        key = (m["scope"], relative(m["path"]))
        require(key not in seen, "duplicate_material")
        seen.add(key)
        require(m["scope"] == "repository-root" and isinstance(m["raw_checkout_bytes"], int) and
                m["raw_checkout_bytes"] > 0 and re.fullmatch(r"[0-9a-f]{40}", m["git_blob"]) and
                all(SHA.fullmatch(m[k]) for k in ("git_blob_content_sha256", "raw_checkout_sha256")),
                "material_fields")
    m = material["materials"][0]
    require(m["path"] == "LICENSE" and m["git_blob"] == "81825a2dd0f94f54f181f8372fdef9e8c8a27e1e" and
            m["raw_checkout_bytes"] == 11337 and
            m["git_blob_content_sha256"] == m["raw_checkout_sha256"] ==
            "71c1eb4a9b4476c4ce38f5d723fbdd3572a743fcc9338fa23a3c5b9d40a6547a", "fixed_material")
    require(material["identity"]["current_checkout_verification"] == {
        "git_commit": REV, "tracked_files_verified_against_git_blobs": 83, "raw_lf_files": 83}, "current_checkout")
    require(record_digest(material["modification_notices"]) == MODIFICATION_NOTICES_SHA256, "modification_notices")
    notices = material["modification_notices"]
    require(notices["authorship_identity"] == notices["rights_holder"] == "UNVERIFIED" and
            notices["legal_clearance"] is False, "modification_boundary")
    require(exact_set([relative(x["path"]) for x in notices["file_notices"]], "notice_paths") == {
        "Cargo.toml", "src/platform/windows/device.rs", "src/platform/windows/tap/iface.rs",
        "src/platform/windows/tun/create_retry.rs", "src/platform/windows/tun/mod.rs"}, "notice_paths")
    require(relative(notices["modification_statement"]["path"]) == "NEXTFO-MODIFICATIONS.md" and
            notices["modification_statement"]["scope"] == "fork-modification-and-attribution-statement-not-license-grant",
            "notice_statement")
    return {"packages": len(after), "edges": len(after_edges), "unchanged_identities": 504}



def run_tests(original):
    # Variants are exclusively in memory; no Cargo sources or temporary files.
    def mutated(index, edit):
        raw = copy.deepcopy(original)
        records = {i: decode(raw[FILES[i]]) for i in (0, 1, 4, 5, 6)}
        edit(records[index])
        def put(i):
            raw[FILES[i]] = (json.dumps(records[i], sort_keys=True) + "\n").encode()
        put(4)
        records[5]["comparison_to_prior"]["prior_graph_sha256"] = digest(raw[FILES[4]])
        put(5)
        records[1]["graph_sha256"] = digest(raw[FILES[5]])
        put(1)
        records[0]["tun_rs_git_consumer_candidate"]["manifest_sha256"] = digest(raw[FILES[1]])
        put(0)
        records[6]["selected_graph_sha256"] = digest(raw[FILES[5]])
        put(6)
        return raw

    class Fixtures(unittest.TestCase):
        def test_actual_committed_evidence(self):
            self.assertEqual(validate(original), {"packages": 505, "edges": 1615, "unchanged_identities": 504})

        def test_reordered_fields_and_feature_sets(self):
            raw = mutated(5, lambda r: [p["features"].reverse() for p in r["packages"]])
            self.assertEqual(validate(raw)["packages"], 505)

        def test_duplicate_json_member(self):
            with self.assertRaisesRegex(ValueError, "duplicate_json_key"):
                decode(b'{"schema": 1, "schema": 2}')

        def test_missing_input(self):
            raw = dict(original)
            raw.pop(FILES[3])
            with self.assertRaisesRegex(ValueError, "input_roster"):
                validate(raw)

        def test_patch_bytes_mutated(self):
            raw = dict(original)
            raw[FILES[3]] += b"changed"
            with self.assertRaisesRegex(ValueError, "consumer_patch_hash"):
                validate(raw)

        def test_missing_field(self):
            with self.assertRaises(KeyError):
                validate(mutated(1, lambda r: r.pop("tun_rs_git_source")))

        def test_lf_and_crlf_hashes_equal(self):
            for raw in original.values():
                self.assertEqual(digest(raw), digest(raw.replace(b"\r\n", b"\n").replace(b"\n", b"\r\n")))

    def set_key(key, value):
        return lambda r: r.__setitem__(key, value)

    def package_edit(name, key, value):
        return lambda r: next(p for p in r["packages"] if p["name"] == name).__setitem__(key, value)

    cases = [
        ("parent_transient_review_status", 0, lambda r: r["tun_rs_git_consumer_candidate"].__setitem__("status", "candidate-awaiting-root-review-not-product-integrated-not-release-cleared"), "parent_candidate_boundary"),
        ("parent_cleared_status", 0, lambda r: r["tun_rs_git_consumer_candidate"].__setitem__("status", "release-cleared"), "parent_candidate_boundary"),
        ("static_binding_tamper", 1, lambda r: r["source_rebinding"].__setitem__("unchanged_blob_entries", 82), "static_rebinding"),
        ("cargo_result_drift", 1, lambda r: r["validation"].__setitem__("cargo_locked_offline", "BLOCKED"), "local_validation"),
        ("tests_falsely_claimed", 1, lambda r: r["validation"].__setitem__("tests", "PASS"), "local_validation"),
        ("focused_test_count", 1, lambda r: r["validation"]["focused_tests"]["no_process_rules"].__setitem__("passed", 5), "local_validation"),
        ("focused_test_failure", 1, lambda r: r["validation"]["focused_tests"]["no_process_rules"].__setitem__("exit", 1), "local_validation"),
        ("retry_source_drift", 1, lambda r: r["validation"]["focused_tests"]["create_retry_fake"].__setitem__("source_commit", "0" * 40), "local_validation"),
        ("retry_test_count", 1, lambda r: r["validation"]["focused_tests"]["create_retry_fake"].__setitem__("passed", 0), "local_validation"),
        ("live_test_falsely_claimed", 1, lambda r: r["validation"]["focused_tests"].__setitem__("real_network_wintun_adapter_service_install", True), "local_validation"),
        ("focused_test_record_missing", 1, lambda r: r["validation"].pop("focused_tests"), "local_validation"),
        ("build_result_drift", 1, lambda r: r["validation"].__setitem__("build", "NOT_RUN"), "local_validation"),
        ("new_executable_falsely_claimed", 1, lambda r: r["validation"].__setitem__("new_executable", "0" * 64), "local_validation"),
        ("blocker_checksum_tamper", 1, lambda r: r["validation"]["historical_blocker"].__setitem__("checksum", "0" * 64), "local_validation"),
        ("fetch_failure", 1, lambda r: r["validation"]["fetch"].__setitem__("exit", 1), "local_validation"),
        ("cargo_home_isolation_falsely_claimed", 1, lambda r: r["validation"].__setitem__("cargo_home_scope", "isolated-private-cache"), "local_validation"),
        ("target_scope_drift", 1, lambda r: r["validation"].__setitem__("target_scope", "shared-target"), "local_validation"),
        ("combined_isolation_falsely_claimed", 1, lambda r: r["validation"].__setitem__("isolated_cargo_home_and_target", True), "local_validation"),
        ("fetch_checksum_drift", 1, lambda r: r["validation"]["fetch"]["verified_archives"][0].__setitem__("checksum", "0" * 64), "local_validation"),
        ("tree_failure", 1, lambda r: r["validation"]["tree"].__setitem__("exit", 1), "local_validation"),
        ("tree_stdout_drift", 1, lambda r: r["validation"]["tree"].__setitem__("stdout_lines", 0), "local_validation"),
        ("tree_online_command", 1, lambda r: r["validation"]["tree"].__setitem__("command", r["validation"]["tree"]["command"].replace(" --offline", "")), "local_validation"),
        ("build_failure", 1, lambda r: r["validation"].__setitem__("build_exit", 1), "local_validation"),
        ("artifact_hash_drift", 1, lambda r: r["validation"]["new_executable"].__setitem__("sha256", "0" * 64), "local_validation"),
        ("artifact_size_drift", 1, lambda r: r["validation"]["new_executable"].__setitem__("bytes", 0), "local_validation"),
        ("artifact_executed", 1, lambda r: r["validation"]["new_executable"].__setitem__("executed", True), "local_validation"),
        ("artifact_installed", 1, lambda r: r["validation"]["new_executable"].__setitem__("installed", True), "local_validation"),
        ("product_integrated", 1, lambda r: r["validation"].__setitem__("product_integrated", True), "local_validation"),
        ("release_cleared", 1, lambda r: r["validation"].__setitem__("release_status", "RELEASE_CLEARED"), "local_validation"),
        ("historical_static_failure_erased", 1, lambda r: r["historical_670_static_validation"].__setitem__("cargo_locked_offline", "PASS"), "historical_static_validation"),
        ("parent_validation_drift", 0, lambda r: r["tun_rs_git_consumer_candidate"].__setitem__("current_validation", "release-cleared"), "parent_validation"),
        ("historical_build_relabelled", 1, lambda r: r["historical_validation"].__setitem__("tun_rs_git_source", SOURCE), "historical_validation"),
        ("graph_resolution_falsely_claimed", 5, set_key("resolution_status", "PASS"), "graph_validation_status"),
        ("graph_metadata_export_missing", 5, lambda r: r["current_cargo_tree_validation"].__setitem__("full_metadata_graph_regenerated", False), "graph_validation_status"),
        ("graph_cargo_home_scope_drift", 5, lambda r: r["current_cargo_tree_validation"].__setitem__("cargo_home_scope", "isolated-private-cache"), "graph_validation_status"),
        ("graph_target_scope_drift", 5, lambda r: r["current_cargo_tree_validation"].__setitem__("target_scope", "shared-target"), "graph_validation_status"),
        ("old_670_results_relabelled", 1, lambda r: r["historical_670_validation"].__setitem__("tun_rs_git_source", SOURCE), "historical_670_validation"),
        ("old_670_binding_tamper", 1, lambda r: r["historical_670_source_rebinding"].__setitem__("tracked_blob_entries", 83), "historical_670_rebinding"),
        ("metadata_feature_union_used", 5, lambda r: r["current_cargo_tree_validation"].__setitem__("metadata_node_features_used", True), "graph_validation_status"),
        ("tree_identity_ambiguous", 5, lambda r: r["current_cargo_tree_validation"].__setitem__("identity_ambiguities", 1), "graph_validation_status"),
        ("notice_roster_missing", 6, lambda r: r["changed_package"]["modification_notices"]["file_notices"].pop(), "modification_notices"),
        ("notice_hash_tamper", 6, lambda r: r["changed_package"]["modification_notices"]["file_notices"][0].__setitem__("git_blob_content_sha256", "0" * 64), "modification_notices"),
        ("notice_statement_tamper", 6, lambda r: r["changed_package"]["modification_notices"]["modification_statement"].__setitem__("git_blob", "0" * 40), "modification_notices"),
        ("notice_owner_invented", 6, lambda r: r["changed_package"]["modification_notices"].__setitem__("rights_holder", "verified"), "modification_notices"),
        ("notice_legal_clearance", 6, lambda r: r["changed_package"]["modification_notices"].__setitem__("legal_clearance", True), "modification_notices"),
        ("checkout_count_tamper", 6, lambda r: r["changed_package"]["identity"]["current_checkout_verification"].__setitem__("tracked_files_verified_against_git_blobs", 82), "current_checkout"),
        ("material_tree_relabelled", 6, lambda r: r["changed_package"]["identity"].__setitem__("git_tree", "0" * 40), "material_tree"),
        ("absolute_reference", 1, set_key("graph", "/outside.json"), "relative_path"),
        ("parent_reference", 1, set_key("graph", "audit/../outside.json"), "relative_path"),
        ("windows_reference", 1, set_key("graph", "C:\\outside.json"), "relative_path"),
        ("wrong_reference", 1, set_key("graph", "audit/other.json"), "graph_hash"),
        ("wrong_source", 1, set_key("tun_rs_git_source", SOURCE.replace(REV, "0" * 40)), "fixed_source"),
        ("recipe_default_features", 0, set_key("default_features", True), "recipe_features"),
        ("material_text", 6, lambda r: r["changed_package"]["materials"][0].__setitem__("first_lines", "synthetic text"), "material_fields"),
        ("boundary_claim", 1, set_key("status", "release-cleared"), "candidate_boundary"),
        ("lock_drift", 5, set_key("patched_lock_sha256", "0" * 64), "lock_chain"),
        ("wrong_target", 5, set_key("target", "other-target"), "graph_selection"),
        ("wrong_package_count", 5, set_key("package_count", 504), "package_count"),
        ("wrong_edge_count", 5, set_key("edge_count", 1614), "edge_count"),
        ("duplicate_package", 5, lambda r: r["packages"].__setitem__(-1, copy.deepcopy(r["packages"][0])), "duplicate_package"),
        ("duplicate_edge", 5, lambda r: r["edges"].__setitem__(-1, copy.deepcopy(r["edges"][0])), "duplicate_edge"),
        ("open_edge", 5, lambda r: r["edges"][0].__setitem__("to", "missing"), "open_endpoint"),
        ("dev_edge", 5, lambda r: r["edges"][0].__setitem__("kinds", ["dev"]), "edge_kinds"),
        ("missing_checksum", 5, package_edit("aead", "checksum", None), "registry_checksum"),
        ("bad_git_revision", 5, package_edit("tun-rs", "source", SOURCE[:-1]), "git_source"),
        ("ambiguous_short_git_id", 5, package_edit("rustls", "package_id", "git+https://github.com/Watfaq/rustls.git?branch=watfaq%2F0.23.45#0.0.0"), "package_identity"),
        ("unexpected_feature", 5, package_edit("aead", "features", ["invented"]), "unexpected_package_delta"),
        ("duplicate_feature", 5, package_edit("aead", "features", ["alloc", "alloc"]), "package_features"),
        ("missing_comparison", 5, lambda r: r["comparison_to_prior"].__setitem__("changes", []), "reported_delta"),
        ("material_source", 6, lambda r: r["changed_package"].__setitem__("source", "other"), "material_identity"),
        ("material_scope", 6, lambda r: r["changed_package"]["materials"][0].__setitem__("scope", "package"), "material_fields"),
        ("material_path", 6, lambda r: r["changed_package"]["materials"][0].__setitem__("path", "../LICENSE"), "relative_path"),
        ("material_digest", 6, lambda r: r["changed_package"]["materials"][0].__setitem__("git_blob_content_sha256", "0" * 64), "fixed_material"),
        ("material_omitted", 6, lambda r: r["changed_package"].__setitem__("materials", []), "material_roster"),
        ("inventory_hash", 6, set_key("prior_inventory_sha256", "0" * 64), "material_chain"),
    ]
    for name, index, edit, code in cases:
        def test(self, index=index, edit=edit, code=code):
            with self.assertRaisesRegex(ValueError, code):
                validate(mutated(index, edit))
        setattr(Fixtures, "test_" + name, test)
    suite = unittest.defaultTestLoader.loadTestsFromTestCase(Fixtures)
    result = unittest.TextTestRunner(verbosity=1).run(suite)
    require(result.wasSuccessful(), "fixture_failure")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args()
    root = Path(__file__).resolve().parents[2]
    raw = load(root)
    sidecar = sidecar_inputs(root)
    if args.self_test:
        run_tests(raw)
        run_sidecar_tests(sidecar)
    else:
        print(json.dumps(validate(raw), sort_keys=True))
        print(json.dumps(validate_sidecar_data(*sidecar), sort_keys=True))
        print("Evidence consistency only; no build/license/release clearance. Recipient payload remains NOT_BOUND.")


if __name__ == "__main__":
    try:
        main()
    except (ValueError, KeyError, TypeError, OSError, UnicodeError) as error:
        code = str(error) if isinstance(error, ValueError) and re.fullmatch(r"[a-z_]+", str(error)) else "invalid_or_unreadable_evidence"
        print("consumer_evidence_rejected: " + code, file=sys.stderr)
        sys.exit(1)

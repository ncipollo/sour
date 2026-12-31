import json

import pytest

from conftest import FIXTURES, compiled
from sour_policy import Policy, is_public, parse_host

NAMES = sorted(path.name.removesuffix(".compiled.json") for path in FIXTURES.glob("*.compiled.json"))


def test_fixtures_are_found():
    assert "basic" in NAMES


@pytest.mark.parametrize("name", NAMES)
def test_shared_vectors(name):
    policy = Policy((FIXTURES / f"{name}.compiled.json").read_bytes())
    for vector in json.loads((FIXTURES / f"{name}.vectors.json").read_text()):
        allowed = policy.match(vector["host"], vector["port"], vector.get("method"), vector.get("path")) is not None
        assert allowed == vector["allowed"], vector


@pytest.mark.parametrize(
    "host", ["", "a..b", "a b", "user@host", "host:443", "127.1", "0x7f000001", "fe80::1%en0"]
)
def test_unusual_hosts_are_rejected(host):
    assert parse_host(host) is None


@pytest.mark.parametrize(
    "address",
    ["127.0.0.1", "0.0.0.0", "10.0.0.1", "172.16.0.1", "192.168.1.1", "169.254.169.254",
     "100.64.0.1", "224.0.0.1", "::1", "::", "fe80::1", "fc00::1", "fec0::1",
     "::ffff:127.0.0.1", "64:ff9b::7f00:1"],
)
def test_non_public_addresses(address):
    assert not is_public(address)


def test_public_addresses_and_listed_ones():
    assert is_public("1.1.1.1") and is_public("2606:4700:4700::1111")
    policy = Policy(compiled(("ip", "127.0.0.1", [80])))
    assert policy.address_refusal("127.0.0.1", 80) is None
    assert policy.address_refusal("127.0.0.1", 22)


@pytest.mark.parametrize("address", ["127.0.0.1", "10.0.0.1", "192.168.1.1", "::1", "fe80::1"])
def test_allowing_every_host_does_not_reach_the_local_network(address):
    policy = Policy(compiled(("any", "*", [443])))
    assert policy.address_refusal(address, 443) == "resolves to a non-public address"
    assert policy.address_refusal("8.8.8.8", 443) is None


@pytest.mark.parametrize("address", ["1.1.1.1", "::ffff:1.1.1.1", "64:ff9b::101:101"])
def test_a_denied_address_is_refused_even_though_it_is_public(address):
    policy = Policy(compiled(("exact", "a.com", [443]), deny=[("ip", "1.1.1.1", None)]))
    assert policy.address_refusal(address, 443) == "resolves to a denied address"
    assert policy.address_refusal("8.8.8.8", 443) is None


@pytest.mark.parametrize(
    "document",
    [
        b"",
        b"{}",
        b'{"version": 2, "allow": [], "deny": [], "inject": []}',
        b'{"version": true, "allow": [], "deny": [], "inject": []}',
        b'{"version": 1, "allow": [], "deny": [], "inject": [], "allow_all": true}',
        b'{"version": 1, "allow": [], "inject": []}',
        b'{"version": 1, "allow": [], "deny": []}',
        b'{"version": 1, "allow": [], "deny": [], "inject": [{"host": "a.com"}]}',
        b'{"version": 1, "allow": [], "deny": [], "inject": [{"host": "a.com", "header": "X", "value": "v"}]}',
        compiled(inject=[("a b", "X-Key")]),
        compiled(inject=[("a.com", "X Key")]),
        compiled(("any", "a.com", [443])),
        compiled(("exact", "127.0.0.1", [443])),
        compiled(("ip", "a.com", [443])),
        compiled(("exact", "a.com", [])),
        compiled(("exact", "a.com", [0])),
        b'{"version": 1, "allow": [{"match": "exact", "host": "a.com", "ports": null, "methods": null, "paths": null}], "deny": [], "inject": []}',
        compiled(deny=[("exact", "a.com", [])]),
        compiled(deny=[("any", "a.com", None)]),
        compiled(deny=[("any", "*", None)]),
        compiled(("exact", "a.com", [443], [])),
        compiled(("exact", "a.com", [443], ["get"])),
        compiled(("exact", "a.com", [443], ["CONNECT"])),
        compiled(("exact", "a.com", [443], "GET")),
        compiled(("exact", "a.com", [443], None, [])),
        compiled(("exact", "a.com", [443], None, ["a"])),
        compiled(("exact", "a.com", [443], None, ["/a/.."])),
        compiled(("exact", "a.com", [443], None, ["/a*"])),
        compiled(("exact", "a.com", [443], None, "/a")),
    ],
)
def test_invalid_policies_are_rejected(document):
    with pytest.raises(Exception):
        Policy(document)

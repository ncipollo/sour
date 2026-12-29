"""Placeholder until the policy addon is written (issue #7).

It stops mitmproxy at once and never reports ready, so `sour` cannot run an unenforcing proxy.
"""

from mitmproxy import ctx


def running():
    ctx.master.shutdown()

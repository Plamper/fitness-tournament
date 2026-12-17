#!/usr/bin/env python3
"""Generate a P-256 VAPID keypair for Web Push (RFC 8292).

Requires only Python stdlib + `openssl` on PATH.
Prints base64url (no padding) VAPID_PUBLIC_KEY (65-byte uncompressed SEC1 point)
and VAPID_PRIVATE_KEY (32-byte raw scalar) ready for `.dev.vars` or `wrangler secret put`.
"""

import base64
import re
import subprocess
import sys


def b64url(data: bytes) -> str:
    return base64.urlsafe_b64encode(data).rstrip(b"=").decode("ascii")


def parse_hex_block(text: str, header: str) -> bytes:
    pattern = rf"{re.escape(header)}\s*\n((?:\s+[0-9a-fA-F:]+\s*\n)+)"
    match = re.search(pattern, text)
    if not match:
        raise RuntimeError(f"Could not find '{header}' section in openssl output")
    hex_str = re.sub(r"[^0-9a-fA-F]", "", match.group(1))
    return bytes.fromhex(hex_str)


def main() -> int:
    try:
        gen = subprocess.run(
            ["openssl", "ecparam", "-name", "prime256v1", "-genkey", "-noout"],
            check=True,
            capture_output=True,
        )
        txt = subprocess.run(
            ["openssl", "ec", "-text", "-noout"],
            input=gen.stdout,
            check=True,
            capture_output=True,
        ).stdout.decode("utf-8")
    except FileNotFoundError:
        print("Error: `openssl` executable not found on PATH.", file=sys.stderr)
        return 1
    except subprocess.CalledProcessError as exc:
        print(f"Error running openssl: {exc.stderr.decode('utf-8', 'replace')}", file=sys.stderr)
        return 1

    priv_raw = parse_hex_block(txt, "priv:")
    pub_raw = parse_hex_block(txt, "pub:")

    # OpenSSL may emit a leading 0x00 sign byte on 32-byte integers or omit leading zeros
    if len(priv_raw) == 33 and priv_raw[0] == 0:
        priv_raw = priv_raw[1:]
    elif len(priv_raw) < 32:
        priv_raw = priv_raw.rjust(32, b"\x00")

    if len(priv_raw) != 32:
        raise RuntimeError(f"Unexpected private key length: {len(priv_raw)} (expected 32)")
    if len(pub_raw) != 65 or pub_raw[0] != 0x04:
        raise RuntimeError(
            f"Unexpected public key format: len={len(pub_raw)}, prefix=0x{pub_raw[0]:02x}"
        )

    pub_b64 = b64url(pub_raw)
    priv_b64 = b64url(priv_raw)

    print("# Paste into .dev.vars for local testing, or set in Cloudflare via `wrangler secret put`:")
    print(f"VAPID_PUBLIC_KEY={pub_b64}")
    print(f"VAPID_PRIVATE_KEY={priv_b64}")
    print("VAPID_SUBJECT=mailto:admin@plamper.org")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

"""An authenticator in software for compare.py and roundtrip.py: it makes passkeys (ES256) and signs in with
them, as a phone does. Only the standard library, so slow and not safe for real keys: these are random and
gone with the process."""

import base64
import hashlib
import json
import secrets

ORIGIN = "http://localhost"  # what both apps get as NUTREEK_BASE_URL
HERE, VERIFIED, NEW = 0x01, 0x04, 0x40

# The curve P-256 (FIPS 186-4): y^2 = x^3 - 3x + b over P, with the point G of order N.
P = 2**256 - 2**224 + 2**192 + 2**96 - 1
N = 0xFFFFFFFF00000000FFFFFFFFFFFFFFFFBCE6FAADA7179E84F3B9CAC2FC632551
G = (0x6B17D1F2E12C4247F8BCE6E563A440F277037D812DEB33A0F4A13945D898C296,
     0x4FE342E2FE1A7F9B8EE7EB4A7C0F9E162BCE33576B315ECECBB6406837BF51F5)


def add(a, b):
    if a is None or b is None:
        return a or b
    (x1, y1), (x2, y2) = a, b
    if x1 == x2 and y1 != y2:
        return None
    slope = (3 * x1 * x1 - 3) * pow(2 * y1, -1, P) if a == b else (y2 - y1) * pow(x2 - x1, -1, P)
    x = (slope * slope - x1 - x2) % P
    return x, (slope * (x1 - x) - y1) % P


def times(k):
    """The point G, k times."""
    out, point = None, G
    while k:
        if k & 1:
            out = add(out, point)
        point, k = add(point, point), k >> 1
    return out


def encode(raw):
    return base64.urlsafe_b64encode(raw).rstrip(b"=").decode()


def decode(text):
    return base64.urlsafe_b64decode(text + "=" * (-len(text) % 4))


def der(n):
    raw = n.to_bytes(n.bit_length() // 8 + 1, "big")  # with a zero in front when it would look negative
    return b"\x02" + bytes([len(raw)]) + raw


class Key:
    """One passkey. `handle` is the account, as the app named it."""

    def __init__(self):
        self.private = 1 + secrets.randbelow(N - 1)
        self.id = secrets.token_bytes(32)
        self.handle, self.count = b"", 0

    def answer(self, **response):
        id = encode(self.id)
        return {"id": id, "rawId": id, "type": "public-key",
                "response": {name: encode(raw) for name, raw in response.items()}}

    def data(self, flags):
        return hashlib.sha256(b"localhost").digest() + bytes([flags]) + self.count.to_bytes(4, "big")

    def client(self, kind, options):
        challenge = options["publicKey"]["challenge"]
        return json.dumps({"type": kind, "challenge": challenge, "origin": ORIGIN, "crossOrigin": False}).encode()

    def made(self, options):
        """The answer to a registration."""
        self.handle = decode(options["publicKey"]["user"]["id"])
        x, y = (n.to_bytes(32, "big") for n in times(self.private))
        public = b"\xa5\x01\x02\x03\x26\x20\x01\x21\x58\x20" + x + b"\x22\x58\x20" + y
        data = self.data(HERE | VERIFIED | NEW) + bytes(16) + len(self.id).to_bytes(2, "big") + self.id + public
        attestation = b"\xa3cfmtdnonegattStmt\xa0hauthData\x58" + bytes([len(data)]) + data
        return self.answer(attestationObject=attestation, clientDataJSON=self.client("webauthn.create", options))

    def signed(self, options):
        """The answer to a sign-in: each one counts."""
        self.count += 1
        data, client = self.data(HERE | VERIFIED), self.client("webauthn.get", options)
        digest = int.from_bytes(hashlib.sha256(data + hashlib.sha256(client).digest()).digest(), "big")
        nonce = 1 + secrets.randbelow(N - 1)
        r = times(nonce)[0] % N
        s = pow(nonce, -1, N) * (digest + r * self.private) % N
        pair = der(r) + der(s)
        return self.answer(authenticatorData=data, clientDataJSON=client, userHandle=self.handle,
                           signature=b"\x30" + bytes([len(pair)]) + pair)

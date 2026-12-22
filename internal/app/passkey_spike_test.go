//go:build spike

package app

import (
	"bytes"
	"crypto"
	"crypto/ecdsa"
	"crypto/ed25519"
	"crypto/elliptic"
	"crypto/rand"
	"crypto/rsa"
	"crypto/sha256"
	"encoding/binary"
	"encoding/json"
	"os"
	"path/filepath"
	"testing"

	"github.com/fxamacker/cbor/v2"
)

// P04b check 1 (docs/porting-plan/spikes/passkeys.md). For every signature algorithm the app
// accepts it adds a passkey and signs in once through the real routes, then writes the database
// and more answers, signed for the challenge of the Rust test, to SPIKE_OUT. The Rust test in
// rust/spikes/passkeys starts it. The keys are made here and never written.

const (
	flagBE = 0x08
	flagBS = 0x10
)

type spikeKey struct {
	signer crypto.Signer
	hash   crypto.Hash // 0: EdDSA signs the message itself
	opts   crypto.SignerOpts
	cose   map[int]any
}

func newSpikeKey(t *testing.T, alg int, curve elliptic.Curve, rsaBits int) spikeKey {
	t.Helper()
	k := spikeKey{cose: map[int]any{3: alg}}
	switch alg {
	case -7, -257, -37:
		k.hash = crypto.SHA256
	case -35, -258, -38:
		k.hash = crypto.SHA384
	case -36, -259, -39:
		k.hash = crypto.SHA512
	}
	k.opts = k.hash
	var err error
	switch {
	case curve != nil:
		var p *ecdsa.PrivateKey
		p, err = ecdsa.GenerateKey(curve, rand.Reader)
		if err == nil {
			size := (curve.Params().BitSize + 7) / 8
			k.signer = p
			k.cose[1], k.cose[-1] = 2, map[int]int{256: 1, 384: 2, 521: 3}[curve.Params().BitSize]
			k.cose[-2], k.cose[-3] = p.X.FillBytes(make([]byte, size)), p.Y.FillBytes(make([]byte, size))
		}
	case rsaBits != 0:
		var p *rsa.PrivateKey
		p, err = rsa.GenerateKey(rand.Reader, rsaBits)
		if err == nil {
			k.signer = p
			k.cose[1], k.cose[-1], k.cose[-2] = 3, p.N.Bytes(), []byte{1, 0, 1}
		}
		if alg <= -37 && alg >= -39 {
			k.opts = &rsa.PSSOptions{SaltLength: rsa.PSSSaltLengthEqualsHash, Hash: k.hash} // RFC 8230, section 2
		}
	default:
		var pub ed25519.PublicKey
		pub, k.signer, err = ed25519.GenerateKey(rand.Reader)
		k.cose[1], k.cose[-1], k.cose[-2] = 1, 6, []byte(pub)
	}
	if err != nil {
		t.Fatal(err)
	}
	return k
}

func spikeAuthData(flags byte, count uint32) []byte {
	return binary.BigEndian.AppendUint32(append(rpHash(), flagUP|flagUV|flags), count)
}

func (k spikeKey) assertion(t *testing.T, id, handle, auth, cd []byte) map[string]any {
	t.Helper()
	hash := sha256.Sum256(cd)
	msg := append(bytes.Clone(auth), hash[:]...)
	if k.hash != 0 {
		h := k.hash.New()
		h.Write(msg)
		msg = h.Sum(nil)
	}
	sig, err := k.signer.Sign(rand.Reader, msg, k.opts)
	if err != nil {
		t.Fatal(err)
	}
	return map[string]any{"id": b64.EncodeToString(id), "rawId": b64.EncodeToString(id), "type": credTypeName,
		"response": map[string]any{"authenticatorData": b64.EncodeToString(auth), "clientDataJSON": b64.EncodeToString(cd),
			"signature": b64.EncodeToString(sig), "userHandle": b64.EncodeToString(handle)}}
}

func TestSpikePasskeys(t *testing.T) {
	out, challenge := os.Getenv("SPIKE_OUT"), os.Getenv("SPIKE_CHALLENGE")
	if out == "" || challenge == "" {
		t.Fatal("run it through cargo test in rust/spikes/passkeys")
	}
	for _, c := range []struct {
		name   string
		alg    int
		curve  elliptic.Curve
		rsa    int  // bits
		synced bool // backed up and with no counter, like a passkey of a phone; else a counter and one device
	}{
		{"ES256", -7, elliptic.P256(), 0, false},
		{"ES256-synced", -7, elliptic.P256(), 0, true},
		{"ES384", -35, elliptic.P384(), 0, false},
		{"ES512", -36, elliptic.P521(), 0, false},
		{"RS256", -257, nil, 2048, false},
		{"RS256-3072", -257, nil, 3072, false},
		{"RS256-1024", -257, nil, 1024, false},
		{"RS256-4352", -257, nil, 4352, false},
		{"RS384", -258, nil, 2048, false},
		{"RS512", -259, nil, 2048, false},
		{"PS256", -37, nil, 2048, false},
		{"PS256-longsalt", -37, nil, 2048, false},
		{"PS384", -38, nil, 2048, false},
		{"PS512", -39, nil, 2048, false},
		{"EdDSA", -8, nil, 0, false},
	} {
		t.Run(c.name, func(t *testing.T) {
			a, b := passkeyApp(t)
			mustCreateTestUser(t, a, "spike@example.test", "right-password")
			logIn(b, "spike@example.test", "right-password")
			key := newSpikeKey(t, c.alg, c.curve, c.rsa)
			if c.name == "PS256-longsalt" {
				key.opts = &rsa.PSSOptions{SaltLength: rsa.PSSSaltLengthAuto, Hash: key.hash} // the longest that fits
			}
			id := make([]byte, 32)
			_, _ = rand.Read(id)
			var flags byte
			count := func(n uint32) uint32 { return n }
			if c.synced {
				flags, count = flagBE|flagBS, func(uint32) uint32 { return 0 }
			}

			const page = "/settings/security/passkeys/new"
			code, opts := postJSON(b, page, "/settings/security/passkeys/begin", map[string]string{"name": c.name, "password": "right-password"})
			if code != 200 {
				t.Fatalf("begin: %d %v", code, opts)
			}
			handle, _ := b64.DecodeString(opts["publicKey"].(map[string]any)["user"].(map[string]any)["id"].(string))
			cose, _ := cbor.Marshal(key.cose)
			reg := append(spikeAuthData(flags|flagAT, count(1)), make([]byte, 16)...)
			reg = append(binary.BigEndian.AppendUint16(reg, uint16(len(id))), id...)
			obj, _ := cbor.Marshal(map[string]any{"fmt": attestNone, "attStmt": map[string]any{}, "authData": append(reg, cose...)})
			code, res := postJSON(b, page, "/settings/security/passkeys/finish", map[string]any{
				"id": b64.EncodeToString(id), "rawId": b64.EncodeToString(id), "type": credTypeName,
				"response": map[string]any{"attestationObject": b64.EncodeToString(obj),
					"clientDataJSON": b64.EncodeToString(clientData(typeCreate, challengeOf(t, opts)))}})
			if code != 200 {
				t.Fatalf("finish: %d %v", code, res)
			}

			// The control: Go accepts the key, and the row is one that a sign-in has rewritten.
			b2 := newBrowser(t, a)
			_, opts = postJSON(b2, "/login", "/login/passkey/begin", map[string]string{})
			if code, res := postJSON(b2, "/login", "/login/passkey/finish", key.assertion(t, id, handle, spikeAuthData(flags, count(2)), clientData(typeGet, challengeOf(t, opts)))); code != 200 {
				t.Fatalf("Go sign-in: %d %v", code, res)
			}

			sign := func(k spikeKey, flags byte, n uint32) map[string]any {
				return k.assertion(t, id, handle, spikeAuthData(flags, count(n)), clientData(typeGet, challenge))
			}
			// Answers with one wrong field each, signed by the right key.
			auth, cd := spikeAuthData(flags, count(11)), clientData(typeGet, challenge)
			signRaw := func(auth, cd []byte) map[string]any { return key.assertion(t, id, handle, auth, cd) }
			without := func(flag byte) []byte {
				a := bytes.Clone(auth)
				a[32] &^= flag
				return a
			}
			otherRP := sha256.Sum256([]byte("evil.test"))
			var next []any // several: an ECDSA signature has a high or a low s at random
			for n := uint32(3); n < 11; n++ {
				next = append(next, sign(key, flags, n))
			}
			answers, _ := json.Marshal(map[string]any{
				"next":          next,
				"unbacked":      sign(key, flags&^flagBS, 11),
				"stale":         sign(key, flags, 2),
				"be_changed":    sign(key, (flags^flagBE)&^flagBS, 11),
				"wrong_key":     sign(newSpikeKey(t, c.alg, c.curve, c.rsa), flags, 11),
				"bad_challenge": signRaw(auth, clientData(typeGet, b64.EncodeToString(make([]byte, 32)))),
				"bad_origin":    signRaw(auth, bytes.Replace(cd, []byte(testOrigin), []byte("https://evil.test"), 1)),
				"bad_rp":        signRaw(append(otherRP[:], auth[32:]...), cd),
				"no_uv":         signRaw(without(flagUV), cd),
				"no_up":         signRaw(without(flagUP), cd),
			})
			if err := os.WriteFile(filepath.Join(out, c.name+".json"), answers, 0o600); err != nil {
				t.Fatal(err)
			}
			if _, err := a.Store.DB.Exec(`VACUUM INTO ?`, filepath.Join(out, c.name+".db")); err != nil {
				t.Fatal(err)
			}
		})
	}
}

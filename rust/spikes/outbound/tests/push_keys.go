//go:build ignore

// Prints a VAPID pair and a device as the Go app makes and stores them, for tests/push.rs.
// New keys on every run: no private key is kept in the repository.
package main

import (
	"crypto/ecdh"
	"crypto/rand"
	"encoding/base64"
	"encoding/json"
	"os"

	webpush "github.com/SherClockHolmes/webpush-go"
)

func main() {
	private, public, err := webpush.GenerateVAPIDKeys() // as notify.EnsureVAPID
	if err != nil {
		panic(err)
	}
	device, err := ecdh.P256().GenerateKey(rand.Reader)
	if err != nil {
		panic(err)
	}
	auth := make([]byte, 16)
	_, _ = rand.Read(auth)
	b64 := base64.RawURLEncoding.EncodeToString
	_ = json.NewEncoder(os.Stdout).Encode(map[string]string{
		"vapid_public": public, "vapid_private": private,
		"p256dh": b64(device.PublicKey().Bytes()), "auth": b64(auth), "device_private": b64(device.Bytes()),
	})
}

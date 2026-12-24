package notify

import (
	"errors"
	"fmt"
	"net"
	"net/http"
	"net/netip"
	"syscall"
	"time"
)

// cgnat is the shared address space 100.64.0.0/10, which IsPrivate does not cover.
var cgnat = netip.MustParsePrefix("100.64.0.0/10")

// notPublic are the ranges IsPrivate and friends do not cover: "this network", the IETF
// protocol block, benchmarking, reserved, the IPv4-compatible and NAT64 forms of an IPv4
// address (which a gateway may translate to a private one), the discard prefix, the
// local-use NAT64, Teredo and 6to4 blocks, and the old site-local one.
var notPublic = []netip.Prefix{
	netip.MustParsePrefix("0.0.0.0/8"), netip.MustParsePrefix("192.0.0.0/24"), netip.MustParsePrefix("198.18.0.0/15"),
	netip.MustParsePrefix("240.0.0.0/4"), netip.MustParsePrefix("::/96"), netip.MustParsePrefix("64:ff9b::/96"),
	netip.MustParsePrefix("100::/64"), netip.MustParsePrefix("64:ff9b:1::/48"), netip.MustParsePrefix("2001::/32"),
	netip.MustParsePrefix("2002::/16"), netip.MustParsePrefix("fec0::/10"),
}

// ErrNotPublic is what a connection of SafeClient fails with when the address is refused.
var ErrNotPublic = errors.New("not public")

// publicOnly refuses a connection to a loopback, private, link-local, multicast,
// shared or unspecified address. The address is chosen by the user, so without this
// the server would connect to whatever address they give it. It runs on
// the resolved address at dial time, which also covers a name that points inside.
func publicOnly(_, address string, _ syscall.RawConn) error {
	host, _, err := net.SplitHostPort(address)
	if err != nil {
		return err
	}
	ip, err := netip.ParseAddr(host)
	if err != nil { // e.g. «127.0.0.1%zone», which Go on Windows makes of «::%zone»
		return fmt.Errorf("address %s is %w", host, ErrNotPublic)
	}
	// A prefix never contains an address with a zone, and «::%zone» is not IsUnspecified.
	ip = ip.Unmap().WithZone("")
	if ip.IsLoopback() || ip.IsPrivate() || ip.IsLinkLocalUnicast() || ip.IsLinkLocalMulticast() ||
		ip.IsMulticast() || ip.IsUnspecified() || cgnat.Contains(ip) {
		return fmt.Errorf("address %s is %w", ip, ErrNotPublic)
	}
	for _, p := range notPublic {
		if p.Contains(ip) {
			return fmt.Errorf("address %s is %w", ip, ErrNotPublic)
		}
	}
	return nil
}

// SafeClient is the HTTP client for addresses given by a user (push services, store
// plugins, recipe import): public addresses only, no redirects (a push service
// answers 201 or an error), no proxy, a short timeout.
func SafeClient(timeout time.Duration) *http.Client {
	dialer := &net.Dialer{Timeout: timeout, Control: publicOnly}
	return &http.Client{
		Timeout:       timeout,
		CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse },
		Transport: &http.Transport{
			DialContext:         dialer.DialContext,
			TLSHandshakeTimeout: timeout,
			MaxIdleConnsPerHost: 2,
			IdleConnTimeout:     time.Minute,
		},
	}
}

package main

import (
	"crypto/ed25519"
	"crypto/rand"
	"crypto/sha256"
	"crypto/tls"
	"crypto/x509"
	"encoding/hex"
	"encoding/pem"
	"fmt"
	"math/big"
	"net"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

func must(t *testing.T, err error) {
	t.Helper()
	if err != nil {
		t.Fatal(err)
	}
}

type identity struct {
	cert    tls.Certificate
	account string
}

// Issue short-lived identities solely inside this test. TLS verification is
// enabled on both connections, including connections refused by the gateway.
func identities(t *testing.T) (string, []*identity) {
	t.Helper()
	dir := t.TempDir()
	from := time.Now().Add(-time.Minute)
	until := from.Add(time.Hour)
	key, signer, err := ed25519.GenerateKey(rand.Reader)
	must(t, err)
	ca := &x509.Certificate{SerialNumber: big.NewInt(1), NotBefore: from, NotAfter: until,
		IsCA: true, BasicConstraintsValid: true, KeyUsage: x509.KeyUsageCertSign}
	root, err := x509.CreateCertificate(rand.Reader, ca, ca, key, signer)
	must(t, err)
	write := func(path, kind string, data []byte) {
		must(t, os.WriteFile(filepath.Join(dir, path), pem.EncodeToMemory(&pem.Block{Type: kind, Bytes: data}), 0600))
	}
	write("clients.crt", "CERTIFICATE", root)
	var clients []*identity
	for i := 0; i < 4; i++ {
		pub, priv, err := ed25519.GenerateKey(rand.Reader)
		must(t, err)
		c := &x509.Certificate{SerialNumber: big.NewInt(int64(i + 2)), NotBefore: from, NotAfter: until,
			KeyUsage: x509.KeyUsageDigitalSignature, ExtKeyUsage: []x509.ExtKeyUsage{x509.ExtKeyUsageClientAuth}}
		if i == 0 {
			c.IPAddresses = []net.IP{net.IPv4(127, 0, 0, 1)}
			c.ExtKeyUsage = []x509.ExtKeyUsage{x509.ExtKeyUsageServerAuth}
		}
		der, err := x509.CreateCertificate(rand.Reader, c, ca, pub, signer)
		must(t, err)
		if i == 0 {
			encoded, err := x509.MarshalPKCS8PrivateKey(priv)
			must(t, err)
			write("server.crt", "CERTIFICATE", der)
			write("server.key", "PRIVATE KEY", encoded)
			continue
		}
		sum := sha256.Sum256(der)
		clients = append(clients, &identity{tls.Certificate{Certificate: [][]byte{der}, PrivateKey: priv}, hex.EncodeToString(sum[:])})
	}
	return dir, clients
}

func writeAccess(t *testing.T, path, content string) {
	t.Helper()
	must(t, os.WriteFile(path+".new", []byte(content), 0600))
	must(t, os.Rename(path+".new", path))
}

func grantText(world string, owner, viewer *identity) string {
	text := fmt.Sprintf("world %s\nowner %s user1 -\n", world, owner.account)
	if viewer != nil {
		text += "watch " + viewer.account + " invite1 " + time.Now().Add(time.Hour).UTC().Format(time.RFC3339) + "\n"
	}
	return text
}

// A partial update, a duplicate identity or the wrong mounted policy closes
// access. Session keys cannot be reused after the policy comes back.
func TestPolicyAndRetirement(t *testing.T) {
	dir, clients := identities(t)
	path := filepath.Join(dir, "access")
	owner, observer := clients[0], clients[2]
	text := grantText("alpha", owner, observer)
	for _, bad := range []string{
		"", "world alpha\n", strings.Replace(text, "alpha", "beta", 1),
		text + "owner " + clients[1].account + " other -\n",
		text + "watch " + owner.account + " extra 2040-01-01T00:00:00Z\n",
		strings.Replace(text, "invite1", "user1", 1),
		strings.Replace(text, "watch", "player", 1), text + "partial",
		strings.Repeat("x", policyLimit+1),
	} {
		writeAccess(t, path, bad)
		if _, err := readPolicy(path, "alpha"); err == nil {
			t.Fatal("accepted invalid policy")
		}
	}
	writeAccess(t, path, text)
	g, err := newGateway("alpha.test", "alpha", dir, 8080, time.Minute)
	must(t, err)
	rules, err := readPolicy(path, "alpha")
	must(t, err)
	put := func(k string, who *identity, ttl time.Duration) *session {
		s := newSession(who.account, rules[who.account], time.Now().Add(ttl))
		g.auth.sessions[k] = s
		return s
	}
	a := put("active", owner, time.Hour)
	b := put("expired", owner, -time.Minute)
	c := put("invite", observer, time.Hour)
	if g.auth.valid(b) != 401 || g.auth.valid(a) != 200 {
		t.Fatal("session expiration affected another session")
	}
	writeAccess(t, path, strings.Replace(text, "invite1", "invite2", 1))
	if g.auth.valid(c) != 403 || g.auth.valid(a) != 200 {
		t.Fatal("invite was not retired separately")
	}
	must(t, os.Remove(path))
	if g.auth.valid(a) != 503 {
		t.Fatal("missing access file")
	}
	writeAccess(t, path, text)
	if g.auth.valid(a) != 503 || len(g.auth.sessions) != 0 {
		t.Fatal("retired session revived")
	}
}

// Reject ambiguous or cross-origin actions before touching the backend.
func TestRequestBoundary(t *testing.T) {
	dir, clients := identities(t)
	writeAccess(t, filepath.Join(dir, "access"), grantText("alpha", clients[0], clients[2]))
	g, err := newGateway("alpha.test", "alpha", dir, 8080, time.Hour)
	must(t, err)
	for _, tc := range []struct {
		method, path, origin string
		code                 int
	}{
		{"GET", "/", "", 401}, {"GET", "/app.js", "", 401}, {"GET", "/api/status", "", 401},
		{"GET", "/ws?role=watch", "", 403}, {"GET", "/ws?role=player", "https://alpha.test", 401},
		{"GET", "/ws?role=player&role=watch", "https://alpha.test", 400},
		{"GET", "/?token=secret", "", 400}, {"GET", "/auth/login", "", 405},
		{"POST", "/auth/login", "", 403}, {"POST", "/auth/logout", "https://other.test", 403},
	} {
		r := httptest.NewRequest(tc.method, tc.path, nil)
		r.Host = "alpha.test"
		r.TLS = &tls.ConnectionState{}
		if tc.origin != "" {
			r.Header.Set("Origin", tc.origin)
		}
		w := httptest.NewRecorder()
		g.ServeHTTP(w, r)
		if w.Code != tc.code {
			t.Errorf("%s %s returned %d", tc.method, tc.path, w.Code)
		}
		if strings.Contains(w.Body.String(), "player_connected") || w.Header().Get("Cache-Control") != "private, no-store" {
			t.Fatal("pre-login response exposed state or allowed caching")
		}
	}
	c := g.auth.sessionCookie("value", 3600)
	if c.Name != "__Host-crt-alpha" || !c.Secure || !c.HttpOnly || c.SameSite != http.SameSiteStrictMode || c.Path != "/" || c.Domain != "" {
		t.Fatal("session cookie attributes")
	}
}

// The gateway can share a host with other worlds, but an authority must
// match a single canonical browser origin, including non-standard ports.
func TestAuthorityAndLifetime(t *testing.T) {
	dir, ids := identities(t)
	writeAccess(t, filepath.Join(dir, "access"), grantText("alpha", ids[0], nil))
	for _, a := range []string{"alpha.test", "alpha.test:8443", "127.0.0.1:18443", "[::1]:9443"} {
		_, err := newGateway(a, "alpha", dir, 8080, time.Hour)
		must(t, err)
	}
	for _, a := range []string{"", "ALPHA.test", ".test", "a..test", "alpha.test:443", "alpha.test:080", "alpha.test:0", "alpha.test:65536", "alpha.test:", "https://alpha.test", "alpha.test/", "a@alpha.test", "*.test", "[localhost]", "::1", "-a.test"} {
		if _, err := newGateway(a, "alpha", dir, 8080, time.Hour); err == nil {
			t.Errorf("accepted %q", a)
		}
	}
	for _, ttl := range []time.Duration{0, 59 * time.Second, 25 * time.Hour} {
		if _, err := newGateway("alpha.test", "alpha", dir, 8080, ttl); err == nil {
			t.Error("accepted lifetime outside configured bounds")
		}
	}
}

// Use a separate certificate and cookie for each account. Rotating one
// browser session at capacity must not evict an unrelated invite.
func TestSessionRotationAndQuota(t *testing.T) {
	dir, ids := identities(t)
	owner, viewer := ids[0], ids[2]
	w := serveWorld(t, dir, "alpha", grantText("alpha", owner, viewer), 8080)
	a := w.browser(t, owner)
	a.http(t, "POST", "/auth/login", 303)
	old := *a
	for n := 1; n < accountLimit; n++ {
		w.browser(t, owner).http(t, "POST", "/auth/login", 303)
	}
	w.browser(t, owner).http(t, "POST", "/auth/login", 429)
	c := w.browser(t, viewer)
	c.http(t, "POST", "/auth/login", 303)
	a.http(t, "POST", "/auth/login", 303)
	old.http(t, "GET", "/auth", 401)
	a.http(t, "GET", "/auth", 303)
	c.http(t, "GET", "/auth", 303)
	a.http(t, "POST", "/auth/logout", 204)
	w.browser(t, owner).http(t, "POST", "/auth/login", 303)
	writeAccess(t, w.file, grantText("alpha", owner, nil)+"watch "+viewer.account+" invite1 2001-01-01T00:00:00Z\n")
	c.http(t, "GET", "/auth", 403)
	c.http(t, "POST", "/auth/login", 403)
	writeAccess(t, w.file, grantText("alpha", owner, viewer))
	c.http(t, "GET", "/auth", 401)
}

// Keep only the approved watcher fields and count storage notifications
// without retaining paths, diagnostic messages, or snapshot contents.
func TestWatcherAndStorage(t *testing.T) {
	for _, s := range []string{`{"type":"command","command":{"cmd":"key","key":"5"}}`, `{"type":"other"}`, `[]`, `null`} {
		if _, ok := watchRequest([]byte(s)); ok {
			t.Error("unexpected watcher request")
		}
	}
	for _, s := range []string{`{"type":"inspect","x":0,"y":2,"command":{}}`, `{"type":"language","language":"ko","command":{}}`} {
		p, ok := watchRequest([]byte(s))
		if !ok || strings.Contains(string(p), "command") {
			t.Error("watcher request was not normalized")
		}
	}
	g := &gateway{}
	for _, s := range []string{`{"type":"snapshot","reply":"unsaved"}`, `{"type":"refused","code":"slot"}`, `{"type":"snapshot","reply":"done"}`} {
		g.countStorage([]byte(s))
	}
	if g.unsaved.Load() != 1 || g.slotErrors.Load() != 1 {
		t.Error("unexpected storage counters")
	}
}

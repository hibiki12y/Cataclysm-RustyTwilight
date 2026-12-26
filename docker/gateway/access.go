package main

import (
	"context"
	"crypto/rand"
	"crypto/sha256"
	"encoding/base64"
	"encoding/hex"
	"errors"
	"io"
	"net/http"
	"os"
	"regexp"
	"strings"
	"sync"
	"time"
)

const (
	accountLimit = 8
	policyLimit  = 64 << 10
	sessionLimit = 256
)

var (
	identifier    = regexp.MustCompile(`^[a-z0-9][a-z0-9_-]{0,47}$`)
	invalidPolicy = errors.New("invalid access policy")
)

// The certificate's SHA-256 fingerprint is the local account identifier.
// Changing any part of a grant retires sessions issued under the old one.
type grant struct {
	role  string
	id    string
	until time.Time
}

type policy map[string]grant

// Read a small local file, atomically replaced by the operator. A malformed,
// partial or wrong-world file never falls back to the last successful read.
func readPolicy(path, world string) (policy, error) {
	info, err := os.Lstat(path)
	if err != nil || !info.Mode().IsRegular() || info.Size() > policyLimit {
		return nil, invalidPolicy
	}
	f, err := os.Open(path)
	if err != nil {
		return nil, invalidPolicy
	}
	defer f.Close()
	raw, err := io.ReadAll(io.LimitReader(f, policyLimit+1))
	if err != nil || len(raw) > policyLimit {
		return nil, invalidPolicy
	}
	head, rest, found := strings.Cut(string(raw), "\n")
	if !found || head != "world "+world || !identifier.MatchString(world) {
		return nil, invalidPolicy
	}
	grants := make(policy)
	ids := make(map[string]bool)
	owners := 0
	for line := range strings.Lines(rest) {
		row := strings.Fields(line)
		if len(row) == 0 {
			continue
		}
		if len(row) != 4 || !identifier.MatchString(row[2]) || ids[row[2]] {
			return nil, invalidPolicy
		}
		role, account, id, expiry := row[0], row[1], row[2], row[3]
		digest, err := hex.DecodeString(account)
		if err != nil || len(digest) != sha256.Size || account != strings.ToLower(account) {
			return nil, invalidPolicy
		}
		if _, exists := grants[account]; exists {
			return nil, invalidPolicy
		}
		var until time.Time
		switch role {
		case "owner":
			owners++
			if expiry != "-" {
				return nil, invalidPolicy
			}
		case "watch":
			until, err = time.Parse(time.RFC3339, expiry)
			if err != nil || until.IsZero() {
				return nil, invalidPolicy
			}
		default:
			return nil, invalidPolicy
		}
		grants[account] = grant{role: role, id: id, until: until}
		ids[id] = true
	}
	if owners != 1 {
		return nil, invalidPolicy
	}
	return grants, nil
}

type session struct {
	account string
	grant   grant
	expires time.Time
	live    context.Context
	cancel  context.CancelFunc
	// Written before cancellation and immutable thereafter.
	reason int
}

func newSession(account string, g grant, limit time.Time) *session {
	live, cancel := context.WithCancel(context.Background())
	return &session{account: account, grant: g, expires: limit, live: live, cancel: cancel}
}

type access struct {
	mu          sync.Mutex
	file, world string
	ttl         time.Duration
	sessions    map[string]*session
}

func (a *access) retire(key string, status int) {
	s := a.sessions[key]
	delete(a.sessions, key)
	s.reason = status
	s.cancel()
}

// Reload on every access decision and periodically for idle sockets. All
// connections sharing a session observe the same cancellation signal.
func (a *access) reload() policy {
	rules, err := readPolicy(a.file, a.world)
	now := time.Now()
	for key, s := range a.sessions {
		switch {
		case err != nil:
			a.retire(key, http.StatusServiceUnavailable)
		case rules[s.account] != s.grant || s.grant.expired(now):
			a.retire(key, http.StatusForbidden)
		case !now.Before(s.expires):
			a.retire(key, http.StatusUnauthorized)
		}
	}
	return rules
}

func (g grant) expired(now time.Time) bool {
	return !g.until.IsZero() && !now.Before(g.until)
}

func (a *access) refresh() {
	a.mu.Lock()
	defer a.mu.Unlock()
	a.reload()
}

func (a *access) valid(s *session) int {
	a.refresh()
	select {
	case <-s.live.Done():
		return s.reason
	default:
		return http.StatusOK
	}
}

// Cookies have no port boundary. A login on another world on the same
// host must not overwrite the original world's session.
func (a *access) cookieName() string { return "__Host-crt-" + a.world }

func (a *access) sessionCookie(value string, seconds int) *http.Cookie {
	return &http.Cookie{Name: a.cookieName(), Value: value, Path: "/", Secure: true,
		HttpOnly: true, SameSite: http.SameSiteStrictMode, MaxAge: seconds}
}

// The TLS stack verifies the chain. Also bind a cookie to its exact leaf
// certificate and expire the session no later than any certificate in the chain.
func (a *access) authorize(w http.ResponseWriter, r *http.Request) (*session, int) {
	if r.TLS == nil || len(r.TLS.VerifiedChains) == 0 {
		return nil, http.StatusUnauthorized
	}
	chain := r.TLS.VerifiedChains[0]
	leaf := sha256.Sum256(chain[0].Raw)
	account := hex.EncodeToString(leaf[:])
	cookies := r.CookiesNamed(a.cookieName())
	if len(cookies) > 1 {
		return nil, http.StatusUnauthorized
	}
	var key string
	if len(cookies) == 1 {
		key = cookies[0].Value
	}

	a.mu.Lock()
	defer a.mu.Unlock()
	rules := a.reload()
	if rules == nil {
		return nil, http.StatusServiceUnavailable
	}
	now := time.Now()
	limit := now.Add(a.ttl)
	for _, cert := range chain {
		if now.Before(cert.NotBefore) || !now.Before(cert.NotAfter) {
			return nil, http.StatusUnauthorized
		}
		if cert.NotAfter.Before(limit) {
			limit = cert.NotAfter
		}
	}
	g, ok := rules[account]
	if !ok || g.expired(now) {
		return nil, http.StatusForbidden
	}
	current := a.sessions[key]
	if current != nil && current.account != account {
		return nil, http.StatusUnauthorized
	}
	if r.URL.Path == "/auth/login" {
		if current != nil {
			a.retire(key, http.StatusUnauthorized)
		}
		active := 0
		for _, s := range a.sessions {
			if s.account == account {
				active++
			}
		}
		if active >= accountLimit || len(a.sessions) >= sessionLimit {
			return nil, http.StatusTooManyRequests
		}
		var nonce [32]byte
		rand.Read(nonce[:])
		key = base64.RawURLEncoding.EncodeToString(nonce[:])
		s := newSession(account, g, limit)
		a.sessions[key] = s
		http.SetCookie(w, a.sessionCookie(key, int(a.ttl/time.Second)))
		return s, http.StatusOK
	}
	if current == nil {
		return nil, http.StatusUnauthorized
	}
	if r.URL.Path == "/auth/logout" {
		a.retire(key, http.StatusUnauthorized)
		http.SetCookie(w, a.sessionCookie("", -1))
	}
	return current, http.StatusOK
}

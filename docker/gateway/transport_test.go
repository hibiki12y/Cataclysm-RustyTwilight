package main

import (
	"bufio"
	"context"
	"crypto/tls"
	"crypto/x509"
	"errors"
	"io"
	"net"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/coder/websocket"
)

// Hold the first completed TLS write after the browser has received its
// welcome but before the WebSocket library has finished its bookkeeping.
type heldWrite struct {
	net.Conn
	first   sync.Once
	release <-chan struct{}
}

func (c *heldWrite) Write(p []byte) (int, error) {
	n, err := c.Conn.Write(p)
	if err == nil {
		c.first.Do(func() { <-c.release })
	}
	return n, err
}

type holdUpgrade struct {
	http.ResponseWriter
	release <-chan struct{}
}

func (w holdUpgrade) Hijack() (net.Conn, *bufio.ReadWriter, error) {
	conn, rw, err := http.NewResponseController(w.ResponseWriter).Hijack()
	if err != nil {
		return nil, nil, err
	}
	if err := rw.Flush(); err != nil {
		conn.Close()
		return nil, nil, err
	}
	wrapped := &heldWrite{Conn: conn, release: w.release}
	rw.Writer.Reset(wrapped)
	return wrapped, rw, nil
}

// An owner can log out the moment a frame arrives. Revoke the game
// immediately and still return 4401 instead of an unexplained EOF.
func TestLogoutAsWelcomeArrives(t *testing.T) {
	dropped := make(chan struct{})
	game := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		defer close(dropped)
		conn, err := websocket.Accept(w, r, nil)
		if err != nil {
			t.Error(err)
			return
		}
		defer conn.CloseNow()
		ctx, cancel := context.WithTimeout(t.Context(), 10*time.Second)
		defer cancel()
		if err := conn.Write(ctx, websocket.MessageText, []byte(`{"type":"welcome","role":"player"}`)); err != nil {
			t.Error(err)
			return
		}
		if _, _, err := conn.Read(ctx); err == nil {
			t.Error("unexpected command")
		}
	}))
	t.Cleanup(game.Close)
	dir, ids := identities(t)
	release := make(chan struct{})
	unblock := sync.OnceFunc(func() { close(release) })
	defer unblock()
	world := serveWorldThrough(t, dir, "alpha", grantText("alpha", ids[0], nil), game.Listener.Addr().(*net.TCPAddr).Port,
		func(next http.Handler) http.Handler {
			return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
				if r.URL.Path == "/ws" {
					w = holdUpgrade{w, release}
				}
				next.ServeHTTP(w, r)
			})
		})
	a := world.browser(t, ids[0])
	a.http(t, "POST", "/auth/login", 303)
	player := a.ws(t, "player", 101)
	event := time.Now()
	a.http(t, "POST", "/auth/logout", 204)
	select {
	case <-dropped:
	case <-time.After(2 * time.Second):
		t.Fatal("game side still connected during logout")
	}
	unblock()
	closed(t, player, 4401, event)
	a.ws(t, "player", 401)
}

// Use an injected transport timeout to exercise the slow first page
// without sleeping or making any request to a real network service.
type gameTransport func(*http.Request) (*http.Response, error)

func (f gameTransport) RoundTrip(r *http.Request) (*http.Response, error) {
	return f(r)
}

func TestStaticReadTimeout(t *testing.T) {
	for _, tc := range []struct {
		name, path    string
		status, calls int
	}{
		{"first page", "/", 200, 2},
		{"second timeout", "/app.js", 502, 2},
		{"revoked", "/index.html", 403, 1},
		{"policy unavailable", "/style.css", 503, 1},
		{"status", "/api/status", 502, 1},
		{"connection error", "/", 502, 1},
	} {
		t.Run(tc.name, func(t *testing.T) {
			dir, ids := identities(t)
			policy := filepath.Join(dir, "access")
			writeAccess(t, policy, grantText("alpha", ids[0], ids[2]))
			g, err := newGateway("alpha.test", "alpha", dir, 8080, time.Hour)
			must(t, err)
			cert, err := x509.ParseCertificate(ids[2].cert.Certificate[0])
			must(t, err)
			makeRequest := func(method, path string) *http.Request {
				r := httptest.NewRequest(method, path, nil)
				r.Host = g.authority
				r.Header.Set("Origin", "https://"+g.authority)
				r.TLS = &tls.ConnectionState{VerifiedChains: [][]*x509.Certificate{{cert}}}
				return r
			}
			login := httptest.NewRecorder()
			g.ServeHTTP(login, makeRequest("POST", "/auth/login"))
			cookies := login.Result().Cookies()
			if login.Code != 303 || len(cookies) != 1 {
				t.Fatal("expected a login")
			}
			calls := 0
			var end time.Time
			g.client.Transport = gameTransport(func(r *http.Request) (*http.Response, error) {
				calls++
				if r.Method != "GET" || r.URL.Path != tc.path || r.Header.Get("Cookie") != "" {
					t.Fatal("changed upstream request")
				}
				deadline, ok := r.Context().Deadline()
				if !ok || (!end.IsZero() && deadline.After(end)) {
					t.Fatal("read deadline restarted")
				}
				end = deadline
				switch tc.name {
				case "first page":
					if calls == 2 {
						return &http.Response{StatusCode: 200, Header: http.Header{"Content-Type": {"text/html"}}, Body: io.NopCloser(strings.NewReader("ready"))}, nil
					}
				case "revoked":
					writeAccess(t, policy, grantText("alpha", ids[0], nil))
				case "policy unavailable":
					must(t, os.Remove(policy))
				case "connection error":
					return nil, io.ErrUnexpectedEOF
				}
				return nil, os.ErrDeadlineExceeded
			})
			r := makeRequest("GET", tc.path)
			if tc.path == "/" || tc.path == "/index.html" {
				r.URL.RawQuery = "role=watch"
			}
			r.AddCookie(cookies[0])
			w := httptest.NewRecorder()
			g.ServeHTTP(w, r)
			if w.Code != tc.status || calls != tc.calls || (w.Body.String() == "ready") != (w.Code == 200) {
				t.Fatalf("got %d after %d attempt(s), want %d after %d", w.Code, calls, tc.status, tc.calls)
			}
		})
	}
}

// A slow browser must not hold revocation open. Interrupt the blocked
// write, then check the transport has a usable deadline for the close.
func TestRetireDuringBlockedWrite(t *testing.T) {
	server, peer := net.Pipe()
	defer server.Close()
	defer peer.Close()
	transport := &browserTransport{conn: server}
	transport.writes.Lock()
	pending := make(chan error, 1)
	go func() {
		_, err := server.Write([]byte("pending"))
		transport.writes.Unlock()
		pending <- err
	}()
	stopped := make(chan struct{})
	go func() { transport.retire(); close(stopped) }()
	select {
	case <-stopped:
	case <-time.After(2 * time.Second):
		t.Fatal("retirement blocked on a slow reader")
	}
	if !errors.Is(<-pending, os.ErrDeadlineExceeded) {
		t.Fatal("pending write was not interrupted")
	}
	must(t, peer.SetReadDeadline(time.Now().Add(2*time.Second)))
	go func() {
		_, err := server.Write([]byte("close"))
		pending <- err
	}()
	var b [5]byte
	_, err := io.ReadFull(peer, b[:])
	must(t, err)
	must(t, <-pending)
	if string(b[:]) != "close" {
		t.Fatal("unexpected data after cancellation")
	}
}

// A failed bind must never invite a browser to connect to the previous
// owner of the port. Keep the first listener open for the entire test.
func TestOccupiedPortDoesNotAnnounceReadiness(t *testing.T) {
	listener, err := net.Listen("tcp", "127.0.0.1:0")
	must(t, err)
	defer listener.Close()
	srv := &http.Server{Addr: listener.Addr().String()}
	announced := false
	if err := listenAndServeTLS(srv, func() { announced = true }); err == nil {
		t.Fatal("expected the second listener to fail")
	}
	if announced {
		t.Fatal("announced readiness on an occupied port")
	}
}

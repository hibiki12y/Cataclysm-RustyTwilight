package main

import (
	"crypto/tls"
	"crypto/x509"
	"encoding/json"
	"io"
	"net"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"sync/atomic"
	"testing"
	"time"
)

const (
	catalogURL = "/api/creation"
	previewURL = "/api/creation/preview"
	startURL   = "/api/creation/start"
	survivor   = `{"seed":"42","character":{"name":"이현","scenario":"last_flight","profession":"medic_pilot","location":"sloc_field","freeform":true}}`
)

// A signed-out owner following a watch link must return to the waiting
// audience after login. Invitations stay read-only even on the default form.
func TestWatchLogin(t *testing.T) {
	dir, ids := identities(t)
	world := serveWorld(t, dir, "alpha", grantText("alpha", ids[0], ids[2]), 1)
	for _, tc := range []struct {
		name, page, action, target string
		watcher                    bool
	}{
		{"owner", "/", "/auth/login", "/", false},
		{"player", "/?role=player", "/auth/login", "/", false},
		{"owner watching", "/?role=watch", "/auth/login?role=watch", "/?role=watch", false},
		{"owner watching index", "/index.html?role=watch", "/auth/login?role=watch", "/?role=watch", false},
		{"invite", "/", "/auth/login", "/?role=watch", true},
		{"invite watching", "/?role=watch", "/auth/login?role=watch", "/?role=watch", true},
	} {
		t.Run(tc.name, func(t *testing.T) {
			id := ids[0]
			if tc.watcher {
				id = ids[2]
			}
			b := world.browser(t, id)
			page := b.http(t, "GET", tc.page, 401)
			if !strings.Contains(page, `<form method="post" action="`+tc.action+`">`) {
				t.Fatalf("missing login form for %s", tc.page)
			}
			r, err := http.NewRequest("POST", b.url+tc.action, nil)
			must(t, err)
			r.Header.Set("Origin", b.url)
			res, err := b.client.Do(r)
			must(t, err)
			defer res.Body.Close()
			if res.StatusCode != 303 || res.Header.Get("Location") != tc.target || len(res.Cookies()) != 1 {
				t.Fatalf("expected login to %s, got %d %q", tc.target, res.StatusCode, res.Header.Get("Location"))
			}
			b.cookie = res.Cookies()[0]
			b.http(t, "GET", "/auth", 303)
			if tc.watcher {
				b.http(t, "GET", "/?role=player", 403)
				b.http(t, "GET", catalogURL, 403)
			}
		})
	}
	owner := world.browser(t, ids[0])
	for _, query := range []string{"role=player", "role=watch&role=player", "next=/", "role=watch&next=/"} {
		owner.http(t, "POST", "/auth/login?"+query, 400)
	}
	world.browser(t, nil).http(t, "POST", "/auth/login?role=watch", 401)
	world.browser(t, ids[1]).http(t, "POST", "/auth/login?role=watch", 403)
}

// Compare the two grants before the first WebSocket exists. Only the owner
// can read a fixed seed or submit a draft, even by calling the API directly.
func TestCreationAccess(t *testing.T) {
	dir, ids := identities(t)
	var calls atomic.Int32
	game := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		calls.Add(1)
		if r.Header.Get("Cookie") != "" || r.Header.Get("Authorization") != "" ||
			r.Header.Get("X-Forwarded-User") != "" || !strings.HasPrefix(r.Host, "127.0.0.1:") {
			t.Error("browser identity reached game")
		}
		switch r.URL.Path {
		case catalogURL:
			if r.Method != "GET" || r.URL.RawQuery != "lang=en" || r.Header.Get("Origin") != "" {
				t.Error("unexpected catalog request")
			}
		case previewURL, startURL:
			body, err := io.ReadAll(r.Body)
			if err != nil || string(body) != survivor || r.Header.Get("Origin") != "http://"+r.Host ||
				r.Header.Get("Content-Type") != "application/json" || r.Method != "POST" ||
				(r.URL.Path == previewURL && r.URL.RawQuery != "lang=ko") ||
				(r.URL.Path == startURL && r.URL.RawQuery != "") {
				t.Error("incorrect draft, origin or language")
			}
		default:
			t.Error("unexpected upstream route")
		}
		w.Header().Set("Content-Type", "application/json")
		_, _ = io.WriteString(w, `{"ok":true}`)
	}))
	defer game.Close()
	world := serveWorld(t, dir, "alpha", grantText("alpha", ids[0], ids[2]), game.Listener.Addr().(*net.TCPAddr).Port)
	owner, watcher := world.browser(t, ids[0]), world.browser(t, ids[2])
	owner.http(t, "GET", catalogURL, 401)
	owner.request(t, "POST", startURL, strings.NewReader(survivor), 401)
	owner.http(t, "POST", "/auth/login", 303)
	watcher.http(t, "POST", "/auth/login", 303)
	watcher.http(t, "GET", catalogURL+"?lang=en", 403)
	watcher.http(t, "HEAD", catalogURL, 403)
	for _, path := range []string{previewURL, startURL} {
		watcher.request(t, "POST", path, strings.NewReader(survivor), 403)
		owner.http(t, "GET", path, 405)
		owner.http(t, "HEAD", path, 405)
		owner.http(t, "POST", path, 400)
		owner.request(t, "POST", path, strings.NewReader("[]"), 400)
		owner.request(t, "POST", path, strings.NewReader("{"), 400)
		owner.request(t, "POST", path, strings.NewReader(strings.Repeat(" ", maxDraft)+survivor), 413)
	}
	owner.http(t, "POST", catalogURL, 405)
	owner.http(t, "GET", catalogURL+"?lang=en&lang=ko", 400)
	owner.http(t, "GET", catalogURL+"?role=player", 400)
	owner.request(t, "POST", previewURL+"?lang=ja", strings.NewReader(survivor), 400)
	owner.request(t, "POST", startURL+"?lang=en", strings.NewReader(survivor), 400)
	owner.http(t, "GET", "/create.html", 404)
	owner.http(t, "GET", "/lobby.js", 404)
	owner.http(t, "GET", "/api/lobby/me", 404)
	if calls.Load() != 0 {
		t.Fatal("rejected creation request reached the game")
	}
	if owner.http(t, "HEAD", catalogURL+"?lang=en", 200) != "" {
		t.Fatal("catalog HEAD included a body")
	}
	if owner.http(t, "GET", catalogURL+"?lang=en", 200) != `{"ok":true}` {
		t.Fatal("missing catalog")
	}
	for _, path := range []string{previewURL + "?lang=ko", startURL} {
		if owner.request(t, "POST", path, strings.NewReader(survivor), 200) != `{"ok":true}` {
			t.Fatal("missing creation reply")
		}
	}
	if calls.Load() != 4 {
		t.Fatal("missing or duplicated upstream call")
	}
}

// Create an actual non-default survivor, play and reconnect after logout.
// The waiting spectator must see neither the fixed seed nor the draft.
func TestLiveCreation(t *testing.T) {
	port, save := startGame(t, "--seed", "42")
	dir, ids := identities(t)
	world := serveWorld(t, dir, "alpha", grantText("alpha", ids[0], ids[2]), port)
	owner, viewer := world.browser(t, ids[0]), world.browser(t, ids[2])
	owner.http(t, "POST", "/auth/login", 303)
	viewer.http(t, "POST", "/auth/login", 303)
	viewer.http(t, "GET", "/", 303)
	// An outdated allowlist can serve the page but reject its own modules.
	if !strings.Contains(viewer.http(t, "GET", "/?role=watch", 200), `src="create.js?`+browserAssetQuery+`"`) {
		t.Fatal("the waiting page and gateway disagree on the creation script URL")
	}
	for _, asset := range []string{"/create.js", "/creation.js", "/creation-model.js", "/creation.css",
		"/horizon.js", "/lobby-protocol.js", "/lobby.css", "/protocol.js", "/atlas.js",
		"/app.js", "/style.css", "/mobile.css", "/mobile.js", "/audio.js", "/panels.js", "/renderer.js", "/sidebar.js",
		"/fonts/terminus.woff2", "/fonts/unifont-ko.woff2"} {
		viewer.http(t, "GET", asset, 200)
		viewer.http(t, "GET", asset+"?"+browserAssetQuery, 200)
	}
	status := viewer.http(t, "GET", "/api/status", 200)
	if !strings.Contains(status, `"creating":true`) || strings.Contains(status, "seed") {
		t.Fatal("unexpected waiting status")
	}
	viewer.http(t, "GET", catalogURL, 403)
	viewer.request(t, "POST", startURL, strings.NewReader(survivor), 403)
	for _, lang := range []string{"en", "ko"} {
		catalog := owner.http(t, "GET", catalogURL+"?lang="+lang, 200)
		if !strings.Contains(catalog, `"fixed_seed":"42"`) || !strings.Contains(catalog, "last_flight") {
			t.Fatal("missing world seed or scenario")
		}
	}
	preview := owner.request(t, "POST", previewURL+"?lang=en", strings.NewReader(survivor), 200)
	if !strings.Contains(preview, `"valid":true`) {
		t.Fatal("missing preview")
	}
	invalid := strings.Replace(survivor, `"42"`, `"41"`, 1)
	if !strings.Contains(owner.request(t, "POST", startURL, strings.NewReader(invalid), 400), "invalid_character") {
		t.Fatal("missing validation error")
	}
	if _, err := os.Stat(save); !os.IsNotExist(err) {
		t.Fatal("preview or refused launch created a checkpoint")
	}
	if owner.request(t, "POST", startURL, strings.NewReader(survivor), 200) != `{"ok":true}` {
		t.Fatal("missing launch confirmation")
	}
	if strings.Contains(viewer.http(t, "GET", "/api/status", 200), `"creating":true`) {
		t.Fatal("spectator still waiting")
	}
	if !strings.Contains(owner.http(t, "GET", "/", 200), `src="app.js?`+browserAssetQuery+`"`) {
		t.Fatal("the play page and gateway disagree on the game script URL")
	}
	viewer.ws(t, "player", 403)
	player := owner.ws(t, "player", 101)
	observer := viewer.ws(t, "watch", 101)
	const turn = `{"type":"command","command":{"cmd":"key","key":"5"}}`
	send(t, observer, turn)
	if refused := receive(t, observer); string(refused["code"]) != `"read_only"` || len(refused) != 2 {
		t.Fatal("spectator could submit an action or received a private snapshot")
	}
	send(t, player, turn)
	receive(t, player)
	if receive(t, observer)["reply"] != nil {
		t.Fatal("private turn result sent to spectator")
	}
	owner.http(t, "POST", "/auth/logout", 204)
	closed(t, player, 4401, time.Now())
	owner.http(t, "POST", "/auth/login", 303)
	player = owner.ws(t, "player", 101)
	raw, err := os.ReadFile(save)
	must(t, err)
	var slot struct {
		Game struct {
			Actions   string
			Character struct{ Name, Scenario, Profession, Location string }
		}
	}
	must(t, json.Unmarshal(raw, &slot))
	c := slot.Game.Character
	if slot.Game.Actions != "5" || c.Name != "이현" || c.Scenario != "last_flight" ||
		c.Profession != "medic_pilot" || c.Location != "sloc_field" {
		t.Fatalf("wrong saved survivor or turn: %+v", slot.Game)
	}
	send(t, player, `{"type":"command","command":{"cmd":"quit"}}`)
	end := receive(t, observer)
	checkWatcher(t, end)
	if string(end["reply"]) != `"quit"` {
		t.Fatal("spectator did not receive the session end")
	}
}

// Exercise request validation and transport failures without waiting for a
// network timeout. Sign in with the same certificate on every request.
func ownerRequests(t *testing.T) (*gateway, func(string) *http.Request) {
	t.Helper()
	dir, ids := identities(t)
	writeAccess(t, filepath.Join(dir, "access"), grantText("alpha", ids[0], nil))
	g, err := newGateway("alpha.test", "alpha", dir, 1, time.Hour)
	must(t, err)
	cert, err := x509.ParseCertificate(ids[0].cert.Certificate[0])
	must(t, err)
	var cookie *http.Cookie
	request := func(path string) *http.Request {
		var body io.Reader
		if path == previewURL || path == startURL {
			body = strings.NewReader(survivor)
		}
		r := httptest.NewRequest("POST", path, body)
		r.Host = g.authority
		r.Header.Set("Origin", "https://"+g.authority)
		r.Header.Set("Content-Type", "application/json")
		r.TLS = &tls.ConnectionState{VerifiedChains: [][]*x509.Certificate{{cert}}}
		if cookie != nil {
			r.AddCookie(cookie)
		}
		return r
	}
	login := httptest.NewRecorder()
	g.ServeHTTP(login, request("/auth/login"))
	if login.Code != 303 || len(login.Result().Cookies()) != 1 {
		t.Fatal("expected authenticated owner")
	}
	cookie = login.Result().Cookies()[0]
	return g, request
}

// A browser can send JSON only at the declared length, from this exact
// origin and without an alternate encoding. No rejected body reaches CRT.
func TestDraftBoundary(t *testing.T) {
	g, request := ownerRequests(t)
	g.client.Transport = gameTransport(func(*http.Request) (*http.Response, error) {
		t.Fatal("invalid request reached the game")
		return nil, io.ErrUnexpectedEOF
	})
	for _, tc := range []struct {
		name string
		edit func(*http.Request)
		want int
	}{
		{"no origin", func(r *http.Request) { r.Header.Del("Origin") }, 403},
		{"wrong origin", func(r *http.Request) { r.Header.Set("Origin", "https://other.test") }, 403},
		{"duplicate origin", func(r *http.Request) { r.Header.Add("Origin", "https://alpha.test") }, 403},
		{"wrong authority", func(r *http.Request) { r.Host = "other.test" }, 400},
		{"encoded path", func(r *http.Request) { r.URL.RawPath = "/api/creation/%73tart" }, 400},
		{"form", func(r *http.Request) { r.Header.Set("Content-Type", "text/plain") }, 415},
		{"duplicate type", func(r *http.Request) { r.Header.Add("Content-Type", "application/json") }, 415},
		{"compressed", func(r *http.Request) { r.Header.Set("Content-Encoding", "gzip") }, 415},
		{"chunked", func(r *http.Request) { r.TransferEncoding = []string{"chunked"} }, 400},
		{"no length", func(r *http.Request) { r.ContentLength = -1 }, 400},
		{"short body", func(r *http.Request) { r.ContentLength++ }, 400},
		{"extra bytes", func(r *http.Request) { r.ContentLength-- }, 400},
	} {
		t.Run(tc.name, func(t *testing.T) {
			r := request(startURL)
			tc.edit(r)
			w := httptest.NewRecorder()
			g.ServeHTTP(w, r)
			if w.Code != tc.want {
				t.Fatalf("got %d, want %d", w.Code, tc.want)
			}
		})
	}
}

// A timed-out preview or launch must never be replayed. Real validation
// errors from the game must reach the creator so the owner can correct them.
func TestDraftTransport(t *testing.T) {
	g, request := ownerRequests(t)
	for _, tc := range []struct {
		path string
		want int
	}{
		{previewURL, 502}, {startURL, 502}, {startURL, 409}, {startURL, 422},
	} {
		calls := 0
		g.client.Transport = gameTransport(func(r *http.Request) (*http.Response, error) {
			calls++
			if _, bounded := r.Context().Deadline(); !bounded || r.GetBody != nil {
				t.Fatal("unbounded or replayable draft")
			}
			if tc.want == 502 {
				return nil, os.ErrDeadlineExceeded
			}
			return &http.Response{StatusCode: tc.want, Body: io.NopCloser(strings.NewReader(`{"ok":false}`))}, nil
		})
		w := httptest.NewRecorder()
		g.ServeHTTP(w, request(tc.path))
		if w.Code != tc.want || calls != 1 {
			t.Fatalf("%s got %d after %d call(s), want %d after one", tc.path, w.Code, calls, tc.want)
		}
	}
}

// While one tab waits for world generation, a second launch is refused.
// Logging out cancels the pending transport and discards its response.
func TestConcurrentLaunchAndLogout(t *testing.T) {
	g, request := ownerRequests(t)
	ready := make(chan struct{})
	var calls atomic.Int32
	g.client.Transport = gameTransport(func(r *http.Request) (*http.Response, error) {
		if calls.Add(1) != 1 {
			return nil, io.ErrUnexpectedEOF
		}
		close(ready)
		<-r.Context().Done()
		return nil, r.Context().Err()
	})
	send := func(path string) int {
		w := httptest.NewRecorder()
		g.ServeHTTP(w, request(path))
		return w.Code
	}
	done := make(chan int, 1)
	go func() { done <- send(startURL) }()
	select {
	case <-ready:
	case <-time.After(2 * time.Second):
		t.Fatal("launch never reached game")
	}
	if send(startURL) != 409 || calls.Load() != 1 {
		t.Fatal("duplicate launch")
	}
	if send("/auth/logout") != 204 {
		t.Fatal("logout failed")
	}
	select {
	case code := <-done:
		if code != 401 {
			t.Fatalf("revoked launch returned %d", code)
		}
	case <-time.After(2 * time.Second):
		t.Fatal("logout did not cancel the game request")
	}
}

// Lose the access policy between the first and last byte of a valid draft.
// The old session cannot launch even if the monitor has not ticked yet.
func TestRecheckDuringDraftUpload(t *testing.T) {
	g, request := ownerRequests(t)
	var attempts atomic.Int32
	g.client.Transport = gameTransport(func(*http.Request) (*http.Response, error) {
		attempts.Add(1)
		return nil, io.ErrUnexpectedEOF
	})
	r := request(startURL)
	reader, writer := io.Pipe()
	defer writer.Close()
	r.Body = reader
	done := make(chan int, 1)
	go func() {
		defer reader.Close()
		w := httptest.NewRecorder()
		g.ServeHTTP(w, r)
		done <- w.Code
	}()
	_, err := io.WriteString(writer, survivor[:1])
	must(t, err)
	must(t, os.Remove(g.auth.file))
	_, err = io.WriteString(writer, survivor[1:])
	must(t, err)
	must(t, writer.Close())
	if code := <-done; code != 503 || attempts.Load() != 0 {
		t.Fatalf("expected refusal before forwarding, got %d after %d attempts", code, attempts.Load())
	}
}

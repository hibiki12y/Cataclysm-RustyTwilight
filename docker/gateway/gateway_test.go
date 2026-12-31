package main

import (
	"bufio"
	"bytes"
	"context"
	"crypto/tls"
	"encoding/json"
	"fmt"
	"io"
	"net"
	"net/http"
	"net/http/httptest"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"strconv"
	"strings"
	"syscall"
	"testing"
	"time"

	"github.com/coder/websocket"
)

type testWorld struct {
	url, file string
	g         *gateway
	certs     *tls.Config
}

func serveWorld(t *testing.T, directory, name, policy string, port int) *testWorld {
	t.Helper()
	return serveWorldThrough(t, directory, name, policy, port, nil)
}

func serveWorldThrough(t *testing.T, directory, name, policy string, port int, wrap func(http.Handler) http.Handler) *testWorld {
	t.Helper()
	dir := t.TempDir()
	file := filepath.Join(dir, "access")
	writeAccess(t, file, policy)
	server := httptest.NewUnstartedServer(nil)
	g, err := newGateway(server.Listener.Addr().String(), name, dir, port, time.Hour)
	must(t, err)
	config, err := tlsConfig(directory, g.authority)
	must(t, err)
	server.TLS = config
	server.Config.Handler = g
	if wrap != nil {
		server.Config.Handler = wrap(g)
	}
	server.StartTLS()
	ctx, stop := context.WithCancel(context.Background())
	go g.monitor(ctx)
	t.Cleanup(func() { stop(); server.Close(); g.client.CloseIdleConnections() })
	return &testWorld{server.URL, file, g, config}
}

type browser struct {
	client     *http.Client
	url        string
	cookie     *http.Cookie
	cookieName string
}

func (w *testWorld) browser(t *testing.T, identity *identity) *browser {
	c := &tls.Config{RootCAs: w.certs.ClientCAs, MinVersion: tls.VersionTLS13}
	if identity != nil {
		c.Certificates = []tls.Certificate{identity.cert}
	}
	client := &http.Client{Transport: &http.Transport{TLSClientConfig: c}, Timeout: 10 * time.Second,
		CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse }}
	t.Cleanup(client.CloseIdleConnections)
	return &browser{client: client, url: w.url, cookieName: w.g.auth.cookieName()}
}

func (b *browser) http(t *testing.T, method, path string, want int) string {
	t.Helper()
	return b.request(t, method, path, nil, want)
}

func (b *browser) request(t *testing.T, method, path string, data io.Reader, want int) string {
	t.Helper()
	req, err := http.NewRequest(method, b.url+path, data)
	must(t, err)
	if data != nil {
		req.Header.Set("Content-Type", "application/json")
	}
	req.Header.Set("X-Forwarded-User", "test-identity")
	req.Header.Set("Authorization", "Bearer test-value")
	if method == "POST" {
		req.Header.Set("Origin", b.url)
	}
	if b.cookie != nil {
		req.AddCookie(b.cookie)
	}
	res, err := b.client.Do(req)
	must(t, err)
	defer res.Body.Close()
	if res.StatusCode != want {
		t.Fatalf("%s %s returned %d, expected %d", method, path, res.StatusCode, want)
	}
	if path == "/auth/login" && want == 303 {
		cookies := res.Cookies()
		if len(cookies) != 1 || cookies[0].Name != b.cookieName || !cookies[0].Secure ||
			!cookies[0].HttpOnly || cookies[0].SameSite != http.SameSiteStrictMode {
			t.Fatal("missing secure login cookie")
		}
		b.cookie = cookies[0]
	}
	body, err := io.ReadAll(res.Body)
	must(t, err)
	return string(body)
}

func (b *browser) ws(t *testing.T, role string, want int) *websocket.Conn {
	t.Helper()
	head := http.Header{"Origin": {b.url}}
	if b.cookie != nil {
		head.Set("Cookie", b.cookie.Name+"="+b.cookie.Value)
	}
	ctx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
	defer cancel()
	conn, res, err := websocket.Dial(ctx, "wss"+strings.TrimPrefix(b.url, "https")+"/ws?role="+role,
		&websocket.DialOptions{HTTPClient: b.client, HTTPHeader: head})
	if res == nil || res.StatusCode != want {
		t.Fatalf("%s socket expected %d, got %v", role, want, err)
	}
	if want != 101 {
		if err == nil {
			t.Fatal("unauthorized upgrade")
		}
		return nil
	}
	must(t, err)
	t.Cleanup(func() { conn.CloseNow() })
	conn.SetReadLimit(frameLimit)
	msg := receive(t, conn)
	if string(msg["role"]) != strconv.Quote(role) || string(msg["gateway"]) != "true" || string(msg["tilesets"]) != "[]" {
		t.Fatal("incorrect welcome")
	}
	if role == "watch" {
		checkWatcher(t, msg)
	}
	return conn
}

func checkWatcher(t *testing.T, msg fields) {
	t.Helper()
	var snap, hud, scene fields
	must(t, json.Unmarshal(msg["snapshot"], &snap))
	must(t, json.Unmarshal(snap["hud"], &hud))
	must(t, json.Unmarshal(snap["scene"], &scene))
	if len(hud) != 1 || hud["health"] == nil || scene["player"] == nil || string(scene["marks"]) != "[]" ||
		scene["focus"] != nil || string(scene["guided"]) != "0" {
		t.Fatal("watcher projection")
	}
	for _, field := range []string{"screen", "list", "status", "guide", "aim", "grabbed", "injuries_alert", "question", "secret"} {
		if snap[field] != nil {
			t.Fatalf("watcher received %s", field)
		}
	}
}

func receive(t *testing.T, c *websocket.Conn) fields {
	t.Helper()
	ctx, cancel := context.WithTimeout(context.Background(), 8*time.Second)
	defer cancel()
	_, p, err := c.Read(ctx)
	must(t, err)
	var result fields
	must(t, json.Unmarshal(p, &result))
	return result
}

func send(t *testing.T, c *websocket.Conn, data string) {
	t.Helper()
	ctx, cancel := context.WithTimeout(context.Background(), 3*time.Second)
	defer cancel()
	must(t, c.Write(ctx, websocket.MessageText, []byte(data)))
}

func closed(t *testing.T, c *websocket.Conn, code websocket.StatusCode, at time.Time) {
	t.Helper()
	ctx, cancel := context.WithTimeout(context.Background(), 3*time.Second)
	defer cancel()
	_, _, err := c.Read(ctx)
	if websocket.CloseStatus(err) != code {
		t.Fatalf("expected close %d, got %v", code, err)
	}
	t.Logf("policy event %s, received %d after %d ms", at.UTC().Format(time.RFC3339Nano), code, time.Since(at).Milliseconds())
}

// Exercise the authorization boundary over real TLS, including reusing the
// same browser cookie with another certificate and checking upstream headers.
func TestAuthenticatedHTTP(t *testing.T) {
	dir, ids := identities(t)
	count := make(chan string, 8)
	game := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.Header.Get("Cookie") != "" || r.Header.Get("X-Forwarded-User") != "" || r.Header.Get("Authorization") != "" || r.URL.RawQuery != "" ||
			r.Header.Get("Origin") != "" || !strings.HasPrefix(r.Host, "127.0.0.1:") {
			t.Error("browser data reached the game")
		}
		count <- r.URL.Path
		fmt.Fprint(w, "allowed")
	}))
	defer game.Close()
	world := serveWorld(t, dir, "alpha", grantText("alpha", ids[0], ids[2]), game.Listener.Addr().(*net.TCPAddr).Port)
	world.browser(t, nil).http(t, "GET", "/", 401)
	a := world.browser(t, ids[0])
	b := world.browser(t, ids[1])
	c := world.browser(t, ids[2])
	a.http(t, "GET", "/api/status", 401)
	a.http(t, "POST", "/auth/login", 303)
	b.http(t, "POST", "/auth/login", 403)
	c.http(t, "POST", "/auth/login", 303)
	copyC := *c
	copyC.cookie = a.cookie
	copyC.http(t, "GET", "/api/status", 401)
	c.http(t, "GET", "/?role=player", 403)
	c.http(t, "GET", "/api/status?role=player", 403)
	c.http(t, "GET", "/", 303)
	a.http(t, "GET", "/gfx/ASCIITileset/tile_config.json", 404)
	a.http(t, "GET", "/sound/Basic/soundpack.txt", 404)
	a.http(t, "GET", "/api/soundpack/Basic", 404)
	q := "?" + browserAssetQuery
	a.ws(t, "player&"+browserAssetQuery, 400)
	for _, path := range []string{"/app.js?v=unknown", "/app.js?v=cg3", "/app.js?v=cg4", "/app.js?v=cg5", "/app.js?v=cg8", "/app.js?v=cg10", "/app.js?v=cg11", "/app.js?v=cg12", "/app.js?v=cg13", "/app.js?v=cg14", "/app.js?v=cg15", "/app.js?v=cg16", "/app.js?v=cg17", "/app.js?v=cg18", "/app.js?v=cg19", "/app.js?v=cg20", "/app.js?v=cg21", "/app.js?v=cg22", "/app.js?v=cg23", "/app.js?v=cg24", "/app.js?v=cg25", "/app.js?v=cg26", "/app.js?v=cg27", "/app.js?v=cg28", "/app.js?v=cg29", "/app.js?v=cg30", "/app.js?v=cg31", "/app.js?v=cg32", "/app.js?v=cg33", "/app.js?v=cg34", "/app.js" + q + "&" + browserAssetQuery, "/app.js?role=watch",
		"/lobby.js" + q, "/sound/Basic/soundpack.txt" + q, "/gfx/tiles.png" + q,
		"/" + q, "/auth" + q, "/api/status" + q, "/api/creation" + q} {
		a.http(t, "GET", path, 400)
	}
	if len(count) != 0 {
		t.Fatal("denied request reached the game")
	}
	for _, path := range []string{"/", "/style.css" + q, "/api/status?role=player"} {
		if a.http(t, "GET", path, 200) != "allowed" {
			t.Fatal("unexpected response")
		}
	}
	c.http(t, "GET", "/?role=watch", 200)
	if len(count) != 4 {
		t.Fatal("missing authorized requests")
	}
	a.http(t, "POST", "/auth/logout", 204)
	a.http(t, "GET", "/api/status", 401)
	c.http(t, "GET", "/api/status", 200)
	must(t, os.Remove(world.file))
	c.http(t, "GET", "/api/status", 503)
	c.ws(t, "watch", 503)
	if len(count) != 5 {
		t.Fatal("request reached the game during a policy outage")
	}
}

// A local world may have sound packs installed. The text-only gateway never
// serves their manifests or media, so the browser must not advertise them.
func TestPlayerMedia(t *testing.T) {
	source := []byte(`{"type":"welcome","role":"player","tilesets":["ascii"],"default_tileset":"ascii","soundpacks":[{"id":"Basic"}],"default_soundpack":"Basic"}`)
	p, err := project(source, "player", true)
	must(t, err)
	var msg fields
	must(t, json.Unmarshal(p, &msg))
	if string(msg["tilesets"]) != "[]" || msg["default_tileset"] != nil || msg["soundpacks"] != nil || msg["default_soundpack"] != nil {
		t.Fatal("gateway advertised unavailable media")
	}
}

// An explicit allowlist must handle both full and incremental scenes. New
// private fields stay hidden even when the game adds them to a later frame.
func TestProjection(t *testing.T) {
	source := []byte(`{"type":"welcome","role":"watch","snapshot":{"action":8,"scene":{"player":{"at":{"x":1,"y":2},"secret":1,"worn":[9]},"npcs":[{"at":{"x":1,"y":4},"seed":9}],"below":[{"depth":1,"npc":{"hostile":true,"seed":8}}],"delta":true,"marks":[1],"guided":1,"focus":{},"secret":true},"hud":{"health":{"value":3,"secret":6},"seed":9},"secret":42,"status":{"slots":{}},"aim":{},"guide":"x","grabbed":"x","injuries_alert":"x"}}`)
	if _, err := project(source, "player", true); err == nil {
		t.Fatal("role mismatch")
	}
	for _, first := range []bool{true, false} {
		if !first {
			source = bytes.Replace(source, []byte("welcome"), []byte("snapshot"), 1)
		}
		p, err := project(source, "watch", first)
		must(t, err)
		var msg fields
		must(t, json.Unmarshal(p, &msg))
		checkWatcher(t, msg)
		if bytes.Contains(p, []byte("secret")) || bytes.Contains(p, []byte("seed")) || bytes.Contains(p, []byte("worn")) || !bytes.Contains(p, []byte(`"delta":true`)) {
			t.Fatal("scene filtering")
		}
	}
}

// Run with CRT_TEST_BIN and CRT_TEST_DATA to launch a disposable world.
// No saved data or sockets from the user's game are used.
func startGame(t *testing.T, args ...string) (int, string) {
	t.Helper()
	bin, data := os.Getenv("CRT_TEST_BIN"), os.Getenv("CRT_TEST_DATA")
	if bin == "" && data == "" {
		t.Skip("set CRT_TEST_BIN and CRT_TEST_DATA for the live campaign test")
	}
	if !filepath.IsAbs(bin) || !filepath.IsAbs(data) {
		t.Fatal("expected absolute test paths")
	}
	dir := t.TempDir()
	save := filepath.Join(dir, "campaign.json")
	options := []string{"--web", "127.0.0.1:0", "--data-dir", data,
		"--save", save, "--autosave", filepath.Join(dir, "auto.json")}
	cmd := exec.Command(bin, append(options, args...)...)
	cmd.Dir = dir
	cmd.Env = append(cmd.Environ(), "CRT_WEB_ALLOWED_HOSTS=")
	pipe, err := cmd.StderrPipe()
	must(t, err)
	must(t, cmd.Start())
	port := make(chan int, 1)
	go func() {
		pattern := regexp.MustCompile(`listening on http://127\.0\.0\.1:(\d+)`)
		lines := bufio.NewScanner(pipe)
		for lines.Scan() {
			if m := pattern.FindStringSubmatch(lines.Text()); m != nil {
				n, _ := strconv.Atoi(m[1])
				port <- n
			}
		}
		close(port)
	}()
	t.Cleanup(func() {
		_ = cmd.Process.Signal(syscall.SIGTERM)
		done := make(chan error, 1)
		go func() { done <- cmd.Wait() }()
		select {
		case err := <-done:
			if err != nil {
				t.Error("campaign stopped with an error")
			}
		case <-time.After(15 * time.Second):
			_ = cmd.Process.Kill()
			<-done
			t.Error("campaign shutdown timeout")
		}
	})
	select {
	case n := <-port:
		if n == 0 {
			t.Fatal("campaign did not start")
		}
		return n, save
	case <-time.After(45 * time.Second):
		t.Fatal("campaign startup timeout")
	}
	return 0, ""
}

func savedTurns(t *testing.T, path, want string) {
	t.Helper()
	limit := time.Now().Add(8 * time.Second)
	for time.Now().Before(limit) {
		body, err := os.ReadFile(path)
		if err == nil {
			var slot struct{ Game struct{ Actions string } }
			must(t, json.Unmarshal(body, &slot))
			if slot.Game.Actions == want {
				return
			}
		}
		time.Sleep(30 * time.Millisecond)
	}
	t.Fatal("last authorized action was not saved")
}

// Exercise the owner/observer matrix using the actual HTTP, WebSocket,
// read-only refusal and save paths. Revocation must cover idle sockets too.
func TestLiveWorlds(t *testing.T) {
	portA, saveA := startGame(t, "--campaign", "--seed", "42")
	portB, saveB := startGame(t, "--campaign", "--seed", "12345")
	dir, ids := identities(t)
	rules := grantText("alpha", ids[0], ids[2])
	alpha := serveWorld(t, dir, "alpha", rules, portA)
	beta := serveWorld(t, dir, "beta", grantText("beta", ids[1], nil), portB)
	a, b, c := alpha.browser(t, ids[0]), beta.browser(t, ids[1]), alpha.browser(t, ids[2])
	a.ws(t, "player", 401)
	if a.cookieName == b.cookieName {
		t.Fatal("different worlds share a cookie name")
	}
	a.http(t, "POST", "/auth/login", 303)
	b.http(t, "POST", "/auth/login", 303)
	c.http(t, "POST", "/auth/login", 303)
	beta.browser(t, ids[0]).http(t, "POST", "/auth/login", 403)
	beta.browser(t, ids[2]).http(t, "GET", "/api/status", 403)
	a.http(t, "GET", "/", 200)
	c.http(t, "GET", "/app.js", 200)
	player := a.ws(t, "player", 101)
	a.ws(t, "player", 409)
	other := b.ws(t, "player", 101)
	observer := c.ws(t, "watch", 101)
	c.ws(t, "player", 403)
	const turn = `{"type":"command","command":{"cmd":"key","key":"5"}}`
	send(t, observer, turn)
	refused := receive(t, observer)
	if string(refused["code"]) != `"read_only"` {
		t.Fatal("observer was not read-only")
	}
	if len(refused) != 2 || string(refused["type"]) != `"refused"` {
		t.Fatal("read-only refusal must not leak a snapshot")
	}
	send(t, observer, `{"type":"inspect","x":1,"y":1}`)
	if string(receive(t, observer)["type"]) != `"inspect"` {
		t.Fatal("inspect failed")
	}
	send(t, observer, `{"type":"language","language":"en"}`)
	checkWatcher(t, receive(t, observer))
	event := time.Now()
	writeAccess(t, alpha.file, grantText("alpha", ids[0], nil))
	closed(t, observer, 4403, event)
	c.ws(t, "watch", 403)
	send(t, player, turn)
	receive(t, player)
	event = time.Now()
	a.http(t, "POST", "/auth/logout", 204)
	closed(t, player, 4401, event)
	if err := player.Write(t.Context(), websocket.MessageText, []byte(turn)); err == nil {
		t.Fatal("command accepted after logout")
	}
	a.ws(t, "player", 401)
	savedTurns(t, saveA, "5")
	a.http(t, "POST", "/auth/login", 303)
	player = a.ws(t, "player", 101)
	event = time.Now()
	alpha.g.auth.mu.Lock()
	alpha.g.auth.sessions[a.cookie.Value].expires = time.Now()
	alpha.g.auth.mu.Unlock()
	closed(t, player, 4401, event)
	a.http(t, "GET", "/api/status", 401)
	a.http(t, "POST", "/auth/login", 303)
	player = a.ws(t, "player", 101)
	event = time.Now()
	must(t, os.Remove(alpha.file))
	closed(t, player, 4503, event)
	a.http(t, "GET", "/api/status", 503)
	a.ws(t, "player", 503)
	writeAccess(t, alpha.file, rules)
	a.http(t, "GET", "/api/status", 401)
	send(t, other, turn)
	receive(t, other)
	send(t, other, turn)
	receive(t, other)
	event = time.Now()
	b.http(t, "POST", "/auth/logout", 204)
	closed(t, other, 4401, event)
	savedTurns(t, saveB, "55")
	savedTurns(t, saveA, "5")
}

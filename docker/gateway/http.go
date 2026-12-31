package main

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net"
	"net/http"
	"strconv"
	"unicode/utf8"
)

const (
	maxDraft  = 4096 // Match MAX_POST_BODY in the game's web server.
	csp       = "default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' data:; connect-src 'self'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'; form-action 'none'"
	loginPage = `<!doctype html><html lang="ko"><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>Rusty Twilight</title><main><h1>Rusty Twilight</h1><p>등록된 개인 인증서로 로그인하세요. Use your registered client certificate.</p><form method="post" action="/auth/login%s"><button type="submit">로그인 · Sign in</button></form></main></html>`
)

func headers(h http.Header) {
	h.Set("Content-Security-Policy", csp)
	h.Set("X-Content-Type-Options", "nosniff")
	h.Set("X-Frame-Options", "DENY")
	h.Set("X-CRT-Gateway", "1")
	h.Set("Strict-Transport-Security", "max-age=31536000")
	h.Set("Cross-Origin-Opener-Policy", "same-origin")
	h.Set("Cross-Origin-Resource-Policy", "same-origin")
	h.Set("Referrer-Policy", "no-referrer")
	h.Set("Permissions-Policy", "camera=(), microphone=(), geolocation=()")
	h.Set("Cache-Control", "private, no-store")
}

func (g *gateway) reject(w http.ResponseWriter, status int) {
	g.rejected[status].Add(1)
	http.Error(w, http.StatusText(status), status)
}

// Match the cache key used by the private creation and play pages.
const browserAssetQuery = "v=cg34"

// Only reviewed browser modules, styles and their fonts may use the cache version.
// The audio module is application code. Media files stay private.
func browserAsset(path string) bool {
	switch path {
	case "/app.js", "/style.css", "/mobile.css", "/mobile.js", "/atlas.js", "/audio.js", "/panels.js", "/renderer.js", "/protocol.js", "/sidebar.js",
		"/create.js", "/creation.js", "/creation-model.js", "/horizon.js", "/lobby-protocol.js", "/lobby.css", "/creation.css",
		"/fonts/terminus.woff2", "/fonts/unifont-ko.woff2":
		return true
	default:
		return false
	}
}

func (g *gateway) ServeHTTP(w http.ResponseWriter, r *http.Request) {
	headers(w.Header())
	select {
	case g.slots <- struct{}{}:
		defer func() { <-g.slots }()
	default:
		g.overloaded.Add(1)
		g.reject(w, http.StatusServiceUnavailable)
		return
	}
	path := r.URL.Path
	draft := path == "/api/creation/preview" || path == "/api/creation/start"
	creation := draft || path == "/api/creation"
	if r.TLS == nil || r.Host != g.authority || r.URL.IsAbs() || r.URL.RawPath != "" ||
		r.URL.ForceQuery || (!draft && r.ContentLength != 0) || len(r.TransferEncoding) > 0 {
		g.reject(w, http.StatusBadRequest)
		return
	}
	post := draft || path == "/auth/login" || path == "/auth/logout"
	if (post && r.Method != "POST") || (!post && r.Method != "GET" && r.Method != "HEAD") ||
		(path == "/ws" && r.Method != "GET") {
		g.reject(w, http.StatusMethodNotAllowed)
		return
	}
	origin := r.Header.Values("Origin")
	if (post || path == "/ws" || len(origin) > 0) &&
		(len(origin) != 1 || origin[0] != "https://"+g.authority) {
		g.reject(w, http.StatusForbidden)
		return
	}
	role := ""
	if path == "/api/creation" || path == "/api/creation/preview" {
		switch r.URL.RawQuery {
		case "", "lang=ko", "lang=en":
		default:
			g.reject(w, http.StatusBadRequest)
			return
		}
	} else if path == "/auth/login" && r.URL.RawQuery == "role=watch" {
		// Only this fixed choice can be carried through sign-in.
		role = "watch"
	} else if browserAsset(path) {
		if r.URL.RawQuery != "" && r.URL.RawQuery != browserAssetQuery {
			g.reject(w, http.StatusBadRequest)
			return
		}
	} else if r.URL.RawQuery != "" {
		if path != "/" && path != "/index.html" && path != "/ws" && path != "/api/status" {
			g.reject(w, http.StatusBadRequest)
			return
		}
		switch r.URL.RawQuery {
		case "role=watch":
			role = "watch"
		case "role=player":
			role = "player"
		default:
			g.reject(w, http.StatusBadRequest)
			return
		}
	}
	s, code := g.auth.authorize(w, r)
	if code != http.StatusOK {
		if code == http.StatusUnauthorized && (path == "/" || path == "/index.html" || path == "/auth") {
			w.Header().Set("Content-Type", "text/html; charset=utf-8")
			w.Header().Set("Content-Security-Policy", "default-src 'none'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'")
			w.Header().Set("Referrer-Policy", "same-origin")
			g.rejected[code].Add(1)
			w.WriteHeader(code)
			suffix := ""
			if role == "watch" {
				suffix = "?role=watch"
			}
			_, _ = fmt.Fprintf(w, loginPage, suffix)
			return
		}
		g.reject(w, code)
		return
	}
	// The catalog can include a fixed world seed. A spectator needs only
	// the waiting page and status until the owner has started the game.
	if (role == "player" || creation) && s.grant.role != "owner" {
		g.reject(w, http.StatusForbidden)
		return
	}
	switch path {
	case "/auth/logout":
		w.WriteHeader(http.StatusNoContent)
		return
	case "/auth", "/auth/login":
		target := "/"
		if s.grant.role == "watch" || role == "watch" {
			target = "/?role=watch"
		}
		http.Redirect(w, r, target, http.StatusSeeOther)
		return
	case "/", "/index.html":
		if s.grant.role == "watch" && role == "" {
			http.Redirect(w, r, "/?role=watch", http.StatusSeeOther)
			return
		}
	case "/ws":
		if role == "" {
			g.reject(w, http.StatusBadRequest)
			return
		}
		g.socket(w, r, s, role)
		return
	case "/api/status", "/api/creation", "/api/creation/preview", "/api/creation/start":
	default:
		if !browserAsset(path) {
			g.reject(w, http.StatusNotFound)
			return
		}
	}
	g.serveGame(w, r, s, creation)
}

// Build the request from scratch. Neither cookies nor forwarding headers
// nor the external authority reach the game. Only creation can send POST.
func (g *gateway) serveGame(w http.ResponseWriter, r *http.Request, s *session, creation bool) {
	ctx, cancel := context.WithTimeout(r.Context(), g.client.Timeout)
	defer cancel()
	stop := context.AfterFunc(s.live, cancel)
	defer stop()
	path := r.URL.Path
	target := "http://" + g.backend + path
	if creation && r.URL.RawQuery != "" {
		target += "?" + r.URL.RawQuery
	}
	draft := r.Method == "POST"
	method := "GET"
	var input io.Reader
	if draft {
		body, status := readDraft(r)
		if status != http.StatusOK {
			g.reject(w, status)
			return
		}
		// Policy can change while the client is still sending its draft.
		if status := g.auth.valid(s); status != http.StatusOK {
			g.reject(w, status)
			return
		}
		if path == "/api/creation/start" {
			if !g.starting.CompareAndSwap(false, true) {
				g.reject(w, http.StatusConflict)
				return
			}
			defer g.starting.Store(false)
		}
		method, input = "POST", bytes.NewReader(body)
	}
	req, err := http.NewRequestWithContext(ctx, method, target, input)
	if err != nil {
		g.reject(w, http.StatusBadGateway)
		return
	}
	if draft {
		req.Header.Set("Origin", "http://"+g.backend)
		req.Header.Set("Content-Type", "application/json")
		// Disable the transport's own body replay on a stale connection.
		req.GetBody = nil
	}
	// A cold static read can exceed the transport's header deadline. Only
	// retry a timed-out, read-only asset request, with fresh authorization
	// and the original total deadline. Never replay a status call or upgrade.
	var resp *http.Response
	for attempt := 0; ; attempt++ {
		resp, err = g.client.Do(req.Clone(ctx))
		if err == nil {
			break
		}
		if status := g.auth.valid(s); status != http.StatusOK {
			g.reject(w, status)
			return
		}
		var timeout net.Error
		if attempt != 0 || creation || path == "/api/status" || ctx.Err() != nil ||
			!errors.As(err, &timeout) || !timeout.Timeout() {
			g.reject(w, http.StatusBadGateway)
			return
		}
	}
	defer resp.Body.Close()
	draftError := draft && (resp.StatusCode == http.StatusBadRequest ||
		resp.StatusCode == http.StatusConflict || resp.StatusCode == http.StatusUnprocessableEntity)
	if resp.StatusCode != http.StatusOK && !draftError {
		g.reject(w, http.StatusBadGateway)
		return
	}
	const maxBody = 1 << 20
	body, err := io.ReadAll(io.LimitReader(resp.Body, maxBody+1))
	if status := g.auth.valid(s); status != http.StatusOK {
		g.reject(w, status)
		return
	}
	if err != nil || len(body) > maxBody || (creation && !json.Valid(body)) {
		g.reject(w, http.StatusBadGateway)
		return
	}
	if creation {
		w.Header().Set("Content-Type", "application/json; charset=utf-8")
	} else {
		w.Header().Set("Content-Type", resp.Header.Get("Content-Type"))
	}
	w.Header().Set("Content-Length", strconv.Itoa(len(body)))
	w.WriteHeader(resp.StatusCode)
	if r.Method != "HEAD" {
		_, _ = w.Write(body)
	}
}

// Only the two owner-only POST routes accept a body. CRT validates the
// character against its own catalog and computes the starting equipment.
func readDraft(r *http.Request) ([]byte, int) {
	if r.ContentLength > maxDraft {
		return nil, http.StatusRequestEntityTooLarge
	}
	if r.ContentLength <= 0 {
		return nil, http.StatusBadRequest
	}
	if types := r.Header.Values("Content-Type"); len(types) != 1 || types[0] != "application/json" ||
		len(r.Header.Values("Content-Encoding")) != 0 {
		return nil, http.StatusUnsupportedMediaType
	}
	body, err := io.ReadAll(io.LimitReader(r.Body, maxDraft+1))
	if err != nil || int64(len(body)) != r.ContentLength || !utf8.Valid(body) ||
		!json.Valid(body) || bytes.TrimSpace(body)[0] != '{' {
		return nil, http.StatusBadRequest
	}
	return body, http.StatusOK
}

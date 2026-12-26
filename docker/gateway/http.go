package main

import (
	"context"
	"errors"
	"io"
	"net"
	"net/http"
	"strconv"
)

const (
	csp       = "default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' data:; connect-src 'self'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'; form-action 'none'"
	loginPage = `<!doctype html><html lang="ko"><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>Rusty Twilight</title><main><h1>Rusty Twilight</h1><p>등록된 개인 인증서로 로그인하세요. Use your registered client certificate.</p><form method="post" action="/auth/login"><button type="submit">로그인 · Sign in</button></form></main></html>`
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
	if r.TLS == nil || r.Host != g.authority || r.URL.IsAbs() || r.URL.RawPath != "" ||
		r.URL.ForceQuery || r.ContentLength != 0 || len(r.TransferEncoding) > 0 {
		g.reject(w, http.StatusBadRequest)
		return
	}
	path := r.URL.Path
	post := path == "/auth/login" || path == "/auth/logout"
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
	if r.URL.RawQuery != "" {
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
			_, _ = io.WriteString(w, loginPage)
			return
		}
		g.reject(w, code)
		return
	}
	if role == "player" && s.grant.role != "owner" {
		g.reject(w, http.StatusForbidden)
		return
	}
	switch path {
	case "/auth/logout":
		w.WriteHeader(http.StatusNoContent)
		return
	case "/auth", "/auth/login":
		target := "/"
		if s.grant.role == "watch" {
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
	case "/api/status", "/app.js", "/style.css", "/atlas.js", "/panels.js", "/renderer.js", "/protocol.js":
	default:
		// No unreviewed tilesets, sound packs, path prefixes or redirects.
		g.reject(w, http.StatusNotFound)
		return
	}
	// Build the request from scratch. Neither cookies nor forwarding headers
	// nor the external authority reach the game.
	ctx, cancel := context.WithTimeout(r.Context(), g.client.Timeout)
	defer cancel()
	stop := context.AfterFunc(s.live, cancel)
	defer stop()
	req, err := http.NewRequestWithContext(ctx, "GET", "http://"+g.backend+path, nil)
	if err != nil {
		g.reject(w, http.StatusBadGateway)
		return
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
		if attempt != 0 || path == "/api/status" || ctx.Err() != nil ||
			!errors.As(err, &timeout) || !timeout.Timeout() {
			g.reject(w, http.StatusBadGateway)
			return
		}
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		g.reject(w, http.StatusBadGateway)
		return
	}
	const maxBody = 1 << 20
	body, err := io.ReadAll(io.LimitReader(resp.Body, maxBody+1))
	if err != nil || len(body) > maxBody {
		g.reject(w, http.StatusBadGateway)
		return
	}
	if status := g.auth.valid(s); status != http.StatusOK {
		g.reject(w, status)
		return
	}
	w.Header().Set("Content-Type", resp.Header.Get("Content-Type"))
	w.Header().Set("Content-Length", strconv.Itoa(len(body)))
	if r.Method == "GET" {
		_, _ = w.Write(body)
	}
}

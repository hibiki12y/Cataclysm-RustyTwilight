package main

import (
	"bufio"
	"context"
	"encoding/base64"
	"encoding/json"
	"errors"
	"net"
	"net/http"
	"strings"
	"sync"
	"time"
	"unicode/utf8"

	"github.com/coder/websocket"
)

const (
	commandLimit = 64 << 10
	frameLimit   = 4 << 20
)

type fields map[string]json.RawMessage

func only(src fields, allowed ...string) fields {
	dst := make(fields)
	for _, key := range allowed {
		if v, ok := src[key]; ok {
			dst[key] = v
		}
	}
	return dst
}

// A resident includes a stable sprite seed at this level and on visible
// floors below. Glyph rendering needs only the position and disposition.
func spectatorDetails(scene, hud fields) bool {
	trim := func(src fields, key string, keys ...string) bool {
		var object fields
		if json.Unmarshal(src[key], &object) != nil || object == nil {
			return false
		}
		src[key], _ = json.Marshal(only(object, keys...))
		return true
	}
	if !trim(scene, "player", "at") || !trim(hud, "health", "value", "max") {
		return false
	}
	for _, key := range []string{"npcs", "below"} {
		if scene[key] == nil {
			continue
		}
		var entries []fields
		if json.Unmarshal(scene[key], &entries) != nil {
			return false
		}
		for i, entry := range entries {
			if key == "npcs" {
				entries[i] = only(entry, "at", "hostile")
			} else {
				if entry["npc"] != nil && !trim(entry, "npc", "at", "hostile") {
					return false
				}
				entries[i] = only(entry, "at", "depth", "terrain", "furniture", "vehicle", "item", "more_items", "body", "npc", "monster")
			}
		}
		scene[key], _ = json.Marshal(entries)
	}
	return true
}

// A spectator gets the map, its memory, the visible actors, the health
// gauge and explicit inspect replies. Keep menu contents, seed, guidance,
// marks, logs, save slots, injuries and targeting details out of the wire.
func project(payload []byte, role string, first bool) ([]byte, error) {
	invalid := errors.New("unexpected game message")
	if !first && role == "player" {
		return payload, nil
	}
	var msg fields
	if json.Unmarshal(payload, &msg) != nil {
		return nil, invalid
	}
	kind := string(msg["type"])
	if first {
		if kind != `"welcome"` || string(msg["role"]) != `"`+role+`"` {
			return nil, invalid
		}
		msg["gateway"] = json.RawMessage("true")
		msg["tilesets"] = json.RawMessage("[]")
		delete(msg, "default_tileset")
		delete(msg, "soundpacks")
		delete(msg, "default_soundpack")
	} else if kind == `"inspect"` {
		return json.Marshal(only(msg, "type", "x", "y", "text"))
	} else if kind != `"snapshot"` && kind != `"refused"` {
		return nil, invalid
	}
	if role == "watch" {
		var snap, scene, hud fields
		if json.Unmarshal(msg["snapshot"], &snap) != nil ||
			json.Unmarshal(snap["scene"], &scene) != nil || scene == nil ||
			json.Unmarshal(snap["hud"], &hud) != nil || !spectatorDetails(scene, hud) {
			return nil, invalid
		}
		scene = only(scene, "delta", "zone", "floor", "width", "height", "ids", "ids_append",
			"cells", "mem", "removed", "bodies", "npcs", "below", "monsters", "player")
		scene["marks"] = json.RawMessage("[]")
		scene["guided"] = json.RawMessage("0")
		snap = only(snap, "language", "action")
		snap["scene"], _ = json.Marshal(scene)
		snap["hud"], _ = json.Marshal(only(hud, "health"))
		snap["map"] = json.RawMessage("true")
		snap["mode"] = json.RawMessage(`"move"`)
		// Only a normal game exit should stop the viewer's reconnect loop.
		quit := kind == `"snapshot"` && string(msg["reply"]) == `"quit"`
		msg = only(msg, "type", "role", "gateway", "tilesets", "locales", "code")
		if quit {
			msg["reply"] = json.RawMessage(`"quit"`)
		}
		msg["snapshot"], _ = json.Marshal(snap)
	}
	return json.Marshal(msg)
}

// Rebuild the only two permitted spectator requests. Normalizing before
// forwarding also keeps the backend's message decoder out of authorization.
func watchRequest(raw []byte) ([]byte, bool) {
	var msg fields
	if json.Unmarshal(raw, &msg) != nil {
		return nil, false
	}
	switch string(msg["type"]) {
	case `"inspect"`:
		msg = only(msg, "type", "x", "y")
	case `"language"`:
		msg = only(msg, "type", "language")
	default:
		return nil, false
	}
	data, err := json.Marshal(msg)
	return data, err == nil
}

// Only replies delivered to the owner count. Observers see the same
// action, so counting their copies would inflate operational metrics.
func (g *gateway) countStorage(payload []byte) {
	var msg struct{ Type, Reply, Code string }
	if json.Unmarshal(payload, &msg) == nil {
		if msg.Type == "snapshot" && msg.Reply == "unsaved" {
			g.unsaved.Add(1)
		}
		if msg.Type == "refused" && msg.Code == "slot" {
			g.slotErrors.Add(1)
		}
	}
}

func upgradeRequest(r *http.Request) bool {
	if r.ProtoMajor != 1 || r.ProtoMinor != 1 ||
		!strings.EqualFold(r.Header.Get("Upgrade"), "websocket") ||
		r.Header.Get("Sec-WebSocket-Version") != "13" ||
		len(r.Header.Values("Sec-WebSocket-Key")) != 1 {
		return false
	}
	key, err := base64.StdEncoding.Strict().DecodeString(r.Header.Get("Sec-WebSocket-Key"))
	if err != nil || len(key) != 16 {
		return false
	}
	for _, h := range r.Header.Values("Connection") {
		for _, token := range strings.Split(h, ",") {
			if strings.EqualFold(strings.TrimSpace(token), "upgrade") {
				return true
			}
		}
	}
	return false
}

// Keep the browser transport so retirement can interrupt a blocked TLS
// write without cancelling the WebSocket library's close handshake.
type browserTransport struct {
	http.ResponseWriter
	conn   net.Conn
	writes sync.Mutex
}

func (w *browserTransport) Hijack() (net.Conn, *bufio.ReadWriter, error) {
	conn, rw, err := http.NewResponseController(w.ResponseWriter).Hijack()
	w.conn = conn
	return conn, rw, err
}

// No new data may be sent after retirement. Interrupt any outstanding
// network write and wait for the writer to leave before sending Close.
// A completed frame may already be visible to the browser before Write
// returns. Cancelling its context there would tear down the socket.
func (w *browserTransport) retire() {
	if w.writes.TryLock() {
		w.writes.Unlock()
		return
	}
	_ = w.conn.SetWriteDeadline(time.Now())
	w.writes.Lock()
	_ = w.conn.SetWriteDeadline(time.Time{})
	w.writes.Unlock()
}

func (g *gateway) socket(w http.ResponseWriter, r *http.Request, s *session, role string) {
	if !upgradeRequest(r) {
		g.reject(w, http.StatusBadRequest)
		return
	}
	// Reserve the upstream slot before returning 101. CRT can still refuse
	// a second player with 409 without displacing the original connection.
	dial, cancelDial := context.WithTimeout(r.Context(), 8*time.Second)
	defer cancelDial()
	stopDial := context.AfterFunc(s.live, cancelDial)
	defer stopDial()
	upstream, resp, err := websocket.Dial(dial, "ws://"+g.backend+"/ws?role="+role, &websocket.DialOptions{
		HTTPClient: g.client, HTTPHeader: http.Header{"Origin": {"http://" + g.backend}},
	})
	if err != nil {
		status := http.StatusBadGateway
		if resp != nil && (resp.StatusCode == http.StatusConflict || resp.StatusCode == http.StatusServiceUnavailable) {
			status = resp.StatusCode
		}
		g.reject(w, status)
		return
	}
	defer upstream.CloseNow()
	upstream.SetReadLimit(frameLimit)
	kind, raw, err := upstream.Read(dial)
	if err != nil || kind != websocket.MessageText {
		g.reject(w, http.StatusBadGateway)
		return
	}
	welcome, err := project(raw, role, true)
	if err != nil || len(welcome) > frameLimit {
		g.reject(w, http.StatusBadGateway)
		return
	}
	if status := g.auth.valid(s); status != http.StatusOK {
		g.reject(w, status)
		return
	}
	browser := &browserTransport{ResponseWriter: w}
	client, err := websocket.Accept(browser, r, nil)
	if err != nil {
		return
	}
	defer client.CloseNow()
	g.active.Add(1)
	defer g.active.Add(-1)
	client.SetReadLimit(commandLimit)
	ctx, stop := context.WithCancel(context.Background())
	defer stop()
	ended := make(chan struct{}, 3)
	send := func(to *websocket.Conn, p []byte) bool {
		parent := s.live
		if to == client {
			// Both game updates and refusal replies use this writer. Check
			// access after obtaining it so a queued reply cannot race logout.
			browser.writes.Lock()
			defer browser.writes.Unlock()
			parent = ctx
		}
		if g.auth.valid(s) != http.StatusOK {
			return false
		}
		timeout, cancel := context.WithTimeout(parent, 4*time.Second)
		defer cancel()
		return to.Write(timeout, websocket.MessageText, p) == nil
	}
	// No detached command queues. Validate just before each write in both
	// directions, including frames already read when a grant was withdrawn.
	relay := func(from, to *websocket.Conn, toBrowser bool) {
		defer func() { ended <- struct{}{} }()
		refusals := 0
		if toBrowser && !send(to, welcome) {
			return
		}
		for {
			kind, data, err := from.Read(ctx)
			if err != nil || kind != websocket.MessageText || !utf8.Valid(data) {
				return
			}
			if toBrowser {
				if role == "player" {
					g.countStorage(data)
				}
				data, err = project(data, role, false)
				if err != nil || len(data) > frameLimit {
					return
				}
			}
			if !toBrowser && role == "watch" {
				var allowed bool
				data, allowed = watchRequest(data)
				if !allowed {
					refusals++
					if refusals > 8 {
						return
					}
					if !send(client, []byte(`{"type":"refused","code":"read_only"}`)) {
						return
					}
					continue
				}
				refusals = 0
			}
			if !send(to, data) {
				return
			}
		}
	}
	go relay(client, upstream, false)
	go relay(upstream, client, true)
	// The two independent WebSocket connections terminate control frames.
	// Check that the browser is still there even when the game is idle.
	go func() {
		defer func() { ended <- struct{}{} }()
		ticker := time.NewTicker(15 * time.Second)
		defer ticker.Stop()
		for {
			select {
			case <-ctx.Done():
				return
			case <-ticker.C:
				limit, cancel := context.WithTimeout(ctx, 5*time.Second)
				err := client.Ping(limit)
				cancel()
				if err != nil {
					return
				}
			}
		}
	}()
	select {
	case <-s.live.Done():
	case <-ended:
	}
	// Drop the game side immediately so it flushes the last approved turn.
	_ = upstream.CloseNow()
	select {
	case <-s.live.Done():
		g.revoked.Add(1)
		browser.retire()
		_ = client.Close(websocket.StatusCode(4000+s.reason), "access ended")
	default:
		_ = client.Close(websocket.StatusGoingAway, "connection ended")
	}
}

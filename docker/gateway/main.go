// Command crt-gateway serves one world over HTTPS and WSS. The only
// upstream is a CRT instance on this network namespace's loopback device.
package main

import (
	"context"
	"crypto/tls"
	"crypto/x509"
	"flag"
	"fmt"
	"io"
	"log"
	"net"
	"net/http"
	"net/netip"
	"net/url"
	"os"
	"os/signal"
	"path/filepath"
	"regexp"
	"strconv"
	"strings"
	"sync/atomic"
	"syscall"
	"time"
)

type gateway struct {
	authority  string
	backend    string
	auth       *access
	client     *http.Client
	slots      chan struct{}
	starting   atomic.Bool
	active     atomic.Int64
	rejected   [600]atomic.Uint64
	overloaded atomic.Uint64
	unsaved    atomic.Uint64
	slotErrors atomic.Uint64
	revoked    atomic.Uint64
}

var hostnameLabel = regexp.MustCompile(`^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$`)

func canonicalHost(u *url.URL) bool {
	host := u.Hostname()
	if addr, err := netip.ParseAddr(host); err == nil {
		return addr.String() == host && addr.Is6() == strings.HasPrefix(u.Host, "[")
	}
	if len(host) > 253 || strings.HasPrefix(u.Host, "[") {
		return false
	}
	for part := range strings.SplitSeq(host, ".") {
		if !hostnameLabel.MatchString(part) {
			return false
		}
	}
	return true
}

func newGateway(authority, world, directory string, port int, ttl time.Duration) (*gateway, error) {
	u, err := url.Parse("https://" + authority)
	if err != nil || u.Host != authority || !canonicalHost(u) || u.User != nil ||
		strings.ContainsAny(authority, "/?#@% \t\r\n") || strings.HasSuffix(authority, ":") ||
		authority != strings.ToLower(authority) || port < 1 || port > 65535 ||
		ttl < time.Minute || ttl > 24*time.Hour {
		return nil, fmt.Errorf("invalid authority, port or lifetime")
	}
	if u.Port() != "" {
		n, err := strconv.Atoi(u.Port())
		if err != nil || n <= 0 || n > 65535 || n == 443 || strconv.Itoa(n) != u.Port() {
			return nil, fmt.Errorf("use the canonical https authority")
		}
	}
	file := filepath.Join(directory, "access")
	if _, err := readPolicy(file, world); err != nil {
		return nil, err
	}
	return &gateway{
		authority: authority, backend: net.JoinHostPort("127.0.0.1", strconv.Itoa(port)),
		auth:  &access{world: world, file: file, ttl: ttl, sessions: make(map[string]*session)},
		slots: make(chan struct{}, 64),
		client: &http.Client{
			Transport: &http.Transport{DisableCompression: true, ResponseHeaderTimeout: 5 * time.Second,
				MaxResponseHeaderBytes: 16 << 10, MaxConnsPerHost: 64, IdleConnTimeout: 10 * time.Second},
			CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse },
			Timeout:       10 * time.Second,
		},
	}, nil
}

func tlsConfig(directory, authority string) (*tls.Config, error) {
	cert, err := tls.LoadX509KeyPair(filepath.Join(directory, "server.crt"), filepath.Join(directory, "server.key"))
	if err != nil {
		return nil, err
	}
	u, err := url.Parse("https://" + authority)
	if err != nil {
		return nil, err
	}
	leaf, err := x509.ParseCertificate(cert.Certificate[0])
	now := time.Now()
	if err != nil || leaf.VerifyHostname(u.Hostname()) != nil || now.Before(leaf.NotBefore) || !now.Before(leaf.NotAfter) {
		return nil, fmt.Errorf("invalid server certificate")
	}
	cert.Leaf = leaf
	pem, err := os.ReadFile(filepath.Join(directory, "clients.crt"))
	pool := x509.NewCertPool()
	if err != nil || !pool.AppendCertsFromPEM(pem) {
		return nil, fmt.Errorf("invalid client CA")
	}
	return &tls.Config{
		MinVersion: tls.VersionTLS13, Certificates: []tls.Certificate{cert},
		ClientAuth: tls.VerifyClientCertIfGiven, ClientCAs: pool, SessionTicketsDisabled: true,
		NextProtos: []string{"http/1.1"},
	}, nil
}

func (g *gateway) monitor(ctx context.Context) {
	tick := time.NewTicker(250 * time.Millisecond)
	stats := time.NewTicker(time.Minute)
	defer tick.Stop()
	defer stats.Stop()
	for {
		select {
		case <-ctx.Done():
			g.auth.mu.Lock()
			for k := range g.auth.sessions {
				g.auth.retire(k, http.StatusServiceUnavailable)
			}
			g.auth.mu.Unlock()
			return
		case <-tick.C:
			g.auth.refresh()
		case <-stats.C:
			counts := make(map[int]uint64)
			for status := range g.rejected {
				if count := g.rejected[status].Swap(0); count > 0 {
					counts[status] = count
				}
			}
			log.Printf("active=%d denied=%v revoked=%d overloaded=%d unsaved=%d slot_errors=%d",
				g.active.Load(), counts, g.revoked.Swap(0), g.overloaded.Swap(0), g.unsaved.Swap(0), g.slotErrors.Swap(0))
		}
	}
}

func listenAndServeTLS(srv *http.Server, ready func()) error {
	// A client may connect as soon as the readiness message is written.
	listener, err := net.Listen("tcp", srv.Addr)
	if err != nil {
		return err
	}
	ready()
	// ServeTLS takes ownership of the bound listener and always closes it.
	return srv.ServeTLS(listener, "", "")
}

func main() {
	authority := flag.String("authority", "", "exact lower-case browser host[:port]")
	world := flag.String("world", "", "world identifier from the access file")
	directory := flag.String("config", "/run/crt", "read-only TLS and access directory")
	listen := flag.String("listen", "127.0.0.1:8443", "TLS listen address")
	port := flag.Int("backend-port", 8080, "private loopback port")
	ttl := flag.Duration("session-lifetime", time.Hour, "absolute session lifetime (1m to 24h)")
	flag.Parse()
	g, err := newGateway(*authority, *world, *directory, *port, *ttl)
	if err != nil {
		log.Fatal("gateway configuration rejected")
	}
	certs, err := tlsConfig(*directory, g.authority)
	if err != nil {
		log.Fatal("gateway TLS configuration rejected")
	}
	ctx, cancel := signal.NotifyContext(context.Background(), syscall.SIGINT, syscall.SIGTERM)
	defer cancel()
	srv := &http.Server{Addr: *listen, Handler: g, TLSConfig: certs,
		ReadHeaderTimeout: 5 * time.Second, ReadTimeout: 10 * time.Second, WriteTimeout: 15 * time.Second,
		IdleTimeout: 30 * time.Second, MaxHeaderBytes: 16 << 10,
		// Keep TLS diagnostics, peer addresses and request details out of logs.
		ErrorLog: log.New(io.Discard, "", 0)}
	go g.monitor(ctx)
	done := make(chan struct{})
	go func() {
		<-ctx.Done()
		limit, stop := context.WithTimeout(context.Background(), 8*time.Second)
		defer stop()
		_ = srv.Shutdown(limit)
		for g.active.Load() > 0 && limit.Err() == nil {
			time.Sleep(20 * time.Millisecond)
		}
		close(done)
	}()
	if err := listenAndServeTLS(srv, func() { log.Print("gateway ready") }); err != http.ErrServerClosed {
		log.Fatal("TLS listener failed")
	}
	<-done
}

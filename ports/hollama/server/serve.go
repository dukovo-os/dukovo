// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

package main

import (
	"context"
	"crypto/sha256"
	"crypto/tls"
	"errors"
	"fmt"
	"io"
	"io/fs"
	"log"
	"mime"
	"net"
	"net/http"
	"net/http/httputil"
	"os"
	"os/signal"
	"path"
	"path/filepath"
	"strconv"
	"strings"
	"sync"
	"syscall"
	"time"
)

const (
	// The port the page is served on when Spark passes no socket, as when
	// the program is run by hand: Hollama's own.
	defaultPort = "4173"
	// Where the page reaches Ollama: Ollama's API is under it.
	ollamaPrefix = "/ollama"
	// Wrong passwords from one address within a minute, after which it
	// waits a minute.
	wrongPasswordsAllowed = 10
	wrongPasswordWindow   = time.Minute
	wrongPasswordWait     = time.Minute
	// What the log says once a password is set after none was.
	passwordSet = "a password is set: the page asks for it"
)

// The types of the files of Hollama's build that Go's own table lacks.
var fileTypes = map[string]string{
	".ico":         "image/x-icon",
	".txt":         "text/plain; charset=utf-8",
	".ttf":         "font/ttf",
	".webmanifest": "application/manifest+json",
	".woff":        "font/woff",
	".woff2":       "font/woff2",
}

// handler answers every request: none without the password; /ollama/ to
// Ollama; the rest from the page's files.
type handler struct {
	// The page's files, by their paths in the URL.
	files    map[string]siteFile
	password *passwordFile
	limiter  *limiter
	proxy    *httputil.ReverseProxy
	// What the log was told last about the password, so that it is told
	// once.
	passwordLog logOnce
	now         func() time.Time
}

func newHandler(files map[string]siteFile, password *passwordFile, ollama string) *handler {
	h := &handler{files: files, password: password, limiter: newLimiter(), now: time.Now}
	h.passwordLog.last = passwordSet
	h.proxy = &httputil.ReverseProxy{
		Rewrite: func(r *httputil.ProxyRequest) {
			r.Out.URL.Scheme = "http"
			r.Out.URL.Host = ollama
			r.Out.URL.Path = strings.TrimPrefix(r.In.URL.Path, ollamaPrefix)
			r.Out.URL.RawPath = strings.TrimPrefix(r.In.URL.RawPath, ollamaPrefix)
			if r.Out.URL.Path == "" {
				r.Out.URL.Path = "/"
			}
			// Ollama on the machine answers only to its own name, and
			// refuses a browser's page from another origin; to Ollama the
			// request is the server's own. The password stays here.
			r.Out.Host = ollama
			r.Out.Header.Del("Origin")
			r.Out.Header.Del("Referer")
			r.Out.Header.Del("Authorization")
			r.Out.Header.Del("Cookie")
		},
		// Each token of an answer reaches the page as Ollama sends it.
		FlushInterval: -1,
		ErrorHandler: func(w http.ResponseWriter, r *http.Request, err error) {
			log.Printf("Ollama at %s: %v", ollama, err)
			http.Error(w, fmt.Sprintf("Ollama does not answer at %s: is its service running?", ollama), http.StatusBadGateway)
		},
	}
	return h
}

func (h *handler) ServeHTTP(w http.ResponseWriter, r *http.Request) {
	header := w.Header()
	header.Set("X-Content-Type-Options", "nosniff")
	header.Set("Referrer-Policy", "no-referrer")
	header.Set("X-Frame-Options", "DENY")
	if !h.allowed(w, r) {
		return
	}
	if r.URL.Path == ollamaPrefix || strings.HasPrefix(r.URL.Path, ollamaPrefix+"/") {
		// The request's body is Ollama's until the proxy has passed all of
		// it on, even once Ollama's answer has begun. Without this, the
		// server reads away and closes what is left of the body as the
		// answer's headers go out; the proxy, still reading it (if only to
		// find its end), then fails, and the answer breaks off.
		_ = http.NewResponseController(w).EnableFullDuplex()
		h.proxy.ServeHTTP(w, r)
		return
	}
	h.serveFile(w, r)
}

// allowed checks the request's password, answering it when it has none or
// a wrong one.
func (h *handler) allowed(w http.ResponseWriter, r *http.Request) bool {
	now := h.now()
	hash, err := h.password.current(now)
	if hash == nil {
		why := "Hollama's page has no password yet. On the server, run: elevate hollama-server password"
		if err != nil {
			why = "Hollama's password cannot be read. On the server, set it again: elevate hollama-server password"
			h.passwordLog.printf("the password: %v", err)
		} else {
			h.passwordLog.printf("no password is set: the page answers nothing until one is (elevate hollama-server password)")
		}
		http.Error(w, why, http.StatusServiceUnavailable)
		return false
	}
	h.passwordLog.printf(passwordSet)
	address := clientAddress(r)
	if wait := h.limiter.waiting(address, now); wait > 0 {
		w.Header().Set("Retry-After", strconv.Itoa(int(wait.Round(time.Second)/time.Second)))
		http.Error(w, "Too many wrong passwords: try again in a minute.", http.StatusTooManyRequests)
		return false
	}
	if _, given, ok := r.BasicAuth(); ok {
		if h.password.matches(hash, given) {
			return true
		}
		if h.limiter.failed(address, now) {
			log.Printf("%s gave %d wrong passwords within a minute: it waits a minute", address, wrongPasswordsAllowed)
		}
	}
	w.Header().Set("WWW-Authenticate", `Basic realm="Hollama", charset="UTF-8"`)
	http.Error(w, "Hollama's page needs its password.", http.StatusUnauthorized)
	return false
}

func clientAddress(r *http.Request) string {
	host, _, err := net.SplitHostPort(r.RemoteAddr)
	if err != nil {
		return r.RemoteAddr
	}
	return host
}

// A file of the page, and its gzipped copy when the build made one.
type siteFile struct {
	path, gzipped string
	// Tags of their contents, by which a browser asks whether its copy is
	// still the file: every file of a bundle has the same time.
	tag, gzippedTag string
}

// readSite lists the files of the folder site, with their tags.
func readSite(site string) (map[string]siteFile, error) {
	files := map[string]siteFile{}
	err := filepath.WalkDir(site, func(file string, entry fs.DirEntry, err error) error {
		if err != nil || !entry.Type().IsRegular() || strings.HasSuffix(file, ".gz") {
			return err
		}
		rel, err := filepath.Rel(site, file)
		if err != nil {
			return err
		}
		f := siteFile{path: file}
		if f.tag, err = contentTag(file); err != nil {
			return err
		}
		if _, err := os.Stat(file + ".gz"); err == nil {
			f.gzipped = file + ".gz"
			if f.gzippedTag, err = contentTag(f.gzipped); err != nil {
				return err
			}
		}
		files[filepath.ToSlash(rel)] = f
		return nil
	})
	if err == nil && files["index.html"].path == "" {
		err = fmt.Errorf("%s has no index.html", site)
	}
	return files, err
}

// contentTag is an entity tag of the file's contents.
func contentTag(file string) (string, error) {
	f, err := os.Open(file)
	if err != nil {
		return "", err
	}
	defer f.Close()
	sum := sha256.New()
	if _, err := io.Copy(sum, f); err != nil {
		return "", err
	}
	return fmt.Sprintf(`"%x"`, sum.Sum(nil)[:12]), nil
}

// serveFile serves a file of the page: a path that is no file is the
// page's own route, which index.html takes, but for the hashed files of
// _app/, which are missing only when the page in the browser is older
// than the bundle. A file's .gz beside it is served to a browser that
// takes gzip.
func (h *handler) serveFile(w http.ResponseWriter, r *http.Request) {
	if r.Method != http.MethodGet && r.Method != http.MethodHead {
		w.Header().Set("Allow", "GET, HEAD")
		http.Error(w, "Only GET and HEAD.", http.StatusMethodNotAllowed)
		return
	}
	name := strings.TrimPrefix(path.Clean("/"+r.URL.Path), "/")
	if name == "" {
		name = "index.html"
	}
	file, ok := h.files[name]
	if !ok {
		if strings.HasPrefix(name, "_app/") {
			http.NotFound(w, r)
			return
		}
		name, file = "index.html", h.files["index.html"]
	}
	header := w.Header()
	if strings.HasPrefix(name, "_app/immutable/") {
		header.Set("Cache-Control", "public, max-age=31536000, immutable")
	} else {
		header.Set("Cache-Control", "no-cache")
	}
	ext := path.Ext(name)
	kind := fileTypes[ext]
	if kind == "" {
		kind = mime.TypeByExtension(ext)
	}
	if kind == "" {
		// A prerendered answer of the page's own API, such as
		// api/metadata.
		kind = "application/json"
	}
	header.Set("Content-Type", kind)
	served, tag := file.path, file.tag
	if file.gzipped != "" {
		header.Add("Vary", "Accept-Encoding")
		if takesGzip(r) {
			served, tag = file.gzipped, file.gzippedTag
			header.Set("Content-Encoding", "gzip")
		}
	}
	f, err := os.Open(served)
	if err != nil {
		log.Printf("%s: %v", served, err)
		http.Error(w, "The file cannot be read.", http.StatusInternalServerError)
		return
	}
	defer f.Close()
	header.Set("ETag", tag)
	http.ServeContent(w, r, name, time.Time{}, f)
}

// takesGzip says whether the request's Accept-Encoding takes gzip.
func takesGzip(r *http.Request) bool {
	for _, field := range r.Header.Values("Accept-Encoding") {
		for _, coding := range strings.Split(field, ",") {
			name, params, _ := strings.Cut(strings.TrimSpace(coding), ";")
			if strings.EqualFold(strings.TrimSpace(name), "gzip") {
				return strings.ReplaceAll(strings.TrimSpace(params), " ", "") != "q=0"
			}
		}
	}
	return false
}

// limiter counts the wrong passwords of each address.
type limiter struct {
	mu    sync.Mutex
	wrong map[string][]time.Time
	// The addresses that wait, until when.
	until map[string]time.Time
}

func newLimiter() *limiter {
	return &limiter{wrong: map[string][]time.Time{}, until: map[string]time.Time{}}
}

// waiting gives how long address still waits, if it does.
func (l *limiter) waiting(address string, now time.Time) time.Duration {
	l.mu.Lock()
	defer l.mu.Unlock()
	until, ok := l.until[address]
	if !ok {
		return 0
	}
	if now.Before(until) {
		return until.Sub(now)
	}
	delete(l.until, address)
	return 0
}

// failed counts a wrong password from address, and says whether it
// makes the address wait.
func (l *limiter) failed(address string, now time.Time) bool {
	l.mu.Lock()
	defer l.mu.Unlock()
	since := now.Add(-wrongPasswordWindow)
	recent := l.wrong[address][:0]
	for _, at := range l.wrong[address] {
		if at.After(since) {
			recent = append(recent, at)
		}
	}
	recent = append(recent, now)
	if len(recent) >= wrongPasswordsAllowed {
		delete(l.wrong, address)
		l.until[address] = now.Add(wrongPasswordWait)
		return true
	}
	l.wrong[address] = recent
	// Addresses that gave a wrong password once and went away are
	// forgotten, so that the lists stay small.
	if len(l.wrong) > 4096 {
		for other, times := range l.wrong {
			if !times[len(times)-1].After(since) {
				delete(l.wrong, other)
			}
		}
	}
	return false
}

// certificate is the pair Spark copied for the service, read again on
// SIGHUP.
type certificate struct {
	folder string
	mu     sync.RWMutex
	pair   *tls.Certificate
}

func (c *certificate) load() error {
	pair, err := tls.LoadX509KeyPair(filepath.Join(c.folder, "fullchain.pem"), filepath.Join(c.folder, "key.pem"))
	if err != nil {
		return err
	}
	c.mu.Lock()
	c.pair = &pair
	c.mu.Unlock()
	return nil
}

func (c *certificate) get(*tls.ClientHelloInfo) (*tls.Certificate, error) {
	c.mu.RLock()
	defer c.mu.RUnlock()
	return c.pair, nil
}

// listener takes the socket Spark passes (ADR 0477), or listens on the
// default port when run by hand.
func listener() (net.Listener, error) {
	if os.Getenv("LISTEN_PID") == strconv.Itoa(os.Getpid()) && os.Getenv("LISTEN_FDS") != "" {
		count, err := strconv.Atoi(os.Getenv("LISTEN_FDS"))
		if err != nil || count != 1 {
			return nil, fmt.Errorf("Spark passed %q sockets, and the service has one", os.Getenv("LISTEN_FDS"))
		}
		file := os.NewFile(3, "socket")
		defer file.Close()
		return net.FileListener(file)
	}
	return net.Listen("tcp", ":"+defaultPort)
}

// serve is the service: it brings the settings up to date, reads them,
// and serves until SIGTERM or SIGINT.
func serve() error {
	log.SetFlags(0)
	log.SetPrefix("hollama-server: ")
	program, err := os.Executable()
	if err != nil {
		return err
	}
	bundle := filepath.Dir(filepath.Dir(program))
	home := os.Getenv("HOME")
	if home == "" {
		return errors.New("HOME, the service's data folder, is not set")
	}
	conf := filepath.Join(home, "conf")
	if err := os.MkdirAll(conf, 0o700); err != nil {
		return err
	}
	if err := installSettings(filepath.Join(bundle, "conf"), conf); err != nil {
		return fmt.Errorf("bringing the settings up to date: %w", err)
	}
	settings, err := readSettings(filepath.Join(conf, "hollama.conf"))
	if err != nil {
		return err
	}
	ln, err := listener()
	if err != nil {
		return err
	}
	files, err := readSite(filepath.Join(bundle, "share", "hollama"))
	if err != nil {
		return err
	}
	h := newHandler(files, newPasswordFile(filepath.Join(conf, "password")), settings.ollama)
	server := &http.Server{
		Handler:           h,
		ReadHeaderTimeout: 10 * time.Second,
		IdleTimeout:       2 * time.Minute,
		ErrorLog:          log.New(os.Stderr, "hollama-server: ", 0),
	}
	var cert *certificate
	if dir := os.Getenv("CERTIFICATES_DIRECTORY"); dir != "" && settings.certificate != "" {
		folder := filepath.Join(dir, settings.certificate)
		if _, err := os.Stat(folder); err == nil {
			cert = &certificate{folder: folder}
			if err := cert.load(); err != nil {
				return fmt.Errorf("the certificate %s: %w", settings.certificate, err)
			}
		}
	}
	if cert != nil {
		server.TLSConfig = &tls.Config{MinVersion: tls.VersionTLS12, GetCertificate: cert.get}
		log.Printf("serving HTTPS with the certificate %s", settings.certificate)
	} else {
		log.Printf("serving HTTP: the password crosses the network unencrypted; give the service the certificate %s for HTTPS", settings.certificate)
	}
	if hash, err := h.password.current(time.Now()); err != nil {
		h.passwordLog.printf("the password: %v", err)
	} else if hash == nil {
		h.passwordLog.printf("no password is set: the page answers nothing until one is (elevate hollama-server password)")
	}

	signals := make(chan os.Signal, 1)
	signal.Notify(signals, syscall.SIGHUP, syscall.SIGTERM, syscall.SIGINT)
	served := make(chan error, 1)
	go func() {
		if cert != nil {
			served <- server.ServeTLS(ln, "", "")
		} else {
			served <- server.Serve(ln)
		}
	}()
	for {
		select {
		case err := <-served:
			return err
		case sig := <-signals:
			if sig == syscall.SIGHUP {
				if cert == nil {
					log.Print("SIGHUP: no certificate to read again; a new one is taken at a restart")
				} else if err := cert.load(); err != nil {
					log.Printf("SIGHUP: the certificate %s: %v; the one before is kept", settings.certificate, err)
				} else {
					log.Printf("SIGHUP: the certificate %s was read again", settings.certificate)
				}
				continue
			}
			ctx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
			err := server.Shutdown(ctx)
			cancel()
			if errors.Is(err, context.DeadlineExceeded) {
				return nil
			}
			return err
		}
	}
}

// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

package main

import (
	"bufio"
	"bytes"
	"compress/gzip"
	"io"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"testing"
	"time"
)

// The test's password, hashed with few rounds to keep the tests quick.
const testPassword = "correct horse"

func writeFile(t *testing.T, path, text string) {
	t.Helper()
	if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(path, []byte(text), 0o644); err != nil {
		t.Fatal(err)
	}
}

func gzipped(t *testing.T, text string) string {
	t.Helper()
	var b bytes.Buffer
	w := gzip.NewWriter(&b)
	w.Write([]byte(text))
	w.Close()
	return b.String()
}

// A site as Hollama's build leaves it, a password file, and a handler of
// them whose clock the test sets, passing /ollama/ to ollama.
type fixture struct {
	t        *testing.T
	password string
	handler  *handler
	now      time.Time
}

func newFixture(t *testing.T, ollama string) *fixture {
	t.Helper()
	dir := t.TempDir()
	site := filepath.Join(dir, "site")
	writeFile(t, filepath.Join(site, "index.html"), "<html>Hollama</html>")
	writeFile(t, filepath.Join(site, "index.html.gz"), gzipped(t, "<html>Hollama</html>"))
	writeFile(t, filepath.Join(site, "_app/immutable/entry/start.abc123.js"), "export {}")
	writeFile(t, filepath.Join(site, "fonts/Inter.woff2"), "wOF2")
	writeFile(t, filepath.Join(site, "api/metadata"), `{"currentVersion":"0.39.0"}`)
	files, err := readSite(site)
	if err != nil {
		t.Fatal(err)
	}
	f := &fixture{t: t, password: filepath.Join(dir, "password"), now: time.Unix(1_800_000_000, 0)}
	f.setPassword(testPassword)
	f.handler = newHandler(files, newPasswordFile(f.password), ollama)
	f.handler.now = func() time.Time { return f.now }
	return f
}

func (f *fixture) setPassword(password string) {
	hash, err := newHash(password, 10)
	if err != nil {
		f.t.Fatal(err)
	}
	writeFile(f.t, f.password, hash.String()+"\n")
	// A new time, as a rename over the file gives it.
	when := f.now.Add(time.Duration(len(password)) * time.Second)
	os.Chtimes(f.password, when, when)
}

// get asks the handler for target with the password given, or none
// when it is "".
func (f *fixture) get(target, password string, header ...string) *httptest.ResponseRecorder {
	r := httptest.NewRequest(http.MethodGet, target, nil)
	r.RemoteAddr = "192.0.2.7:50000"
	if password != "" {
		r.SetBasicAuth("anyone", password)
	}
	for i := 0; i+1 < len(header); i += 2 {
		r.Header.Set(header[i], header[i+1])
	}
	w := httptest.NewRecorder()
	f.handler.ServeHTTP(w, r)
	return w
}

func TestTheSettingsAreReadAndChecked(t *testing.T) {
	dir := t.TempDir()
	conf := filepath.Join(dir, "hollama.conf")
	writeFile(t, conf, "# Ollama\nollama = 10.0.0.5:11434\n\ncertificate = web\n")
	s, err := readSettings(conf)
	if err != nil || s.ollama != "10.0.0.5:11434" || s.certificate != "web" {
		t.Fatalf("got %+v, %v", s, err)
	}
	for text, want := range map[string]string{
		"port = 80\n":                "line 1: port is not a setting",
		"ollama = 127.0.0.1\n":       "not an address and port",
		"certificate = ../x\n":       "not a certificate's name",
		"# fine\nollama 127.0.0.1\n": "line 2: not a comment or name = value",
	} {
		writeFile(t, conf, text)
		if _, err := readSettings(conf); err == nil || !strings.Contains(err.Error(), want) {
			t.Errorf("%q: got %v, want %q", text, err, want)
		}
	}
}

func TestSettingsTheAdministratorChangedStayAcrossAnUpdate(t *testing.T) {
	dir := t.TempDir()
	shipped, conf := filepath.Join(dir, "bundle"), filepath.Join(dir, "conf")
	read := func(name string) string {
		text, err := os.ReadFile(filepath.Join(conf, name))
		if err != nil {
			return "<none>"
		}
		return string(text)
	}
	install := func() {
		t.Helper()
		if err := installSettings(shipped, conf); err != nil {
			t.Fatal(err)
		}
	}
	writeFile(t, filepath.Join(shipped, "hollama.conf"), "v1\n")
	install()
	if read("hollama.conf") != "v1\n" {
		t.Fatalf("first start: %q", read("hollama.conf"))
	}
	// Unchanged by the administrator: the bundle's new version.
	writeFile(t, filepath.Join(shipped, "hollama.conf"), "v2\n")
	install()
	if read("hollama.conf") != "v2\n" || read("hollama.conf.default") != "<none>" {
		t.Fatalf("update: %q, %q", read("hollama.conf"), read("hollama.conf.default"))
	}
	// Changed: it stays, with the bundle's version beside it.
	writeFile(t, filepath.Join(conf, "hollama.conf"), "mine\n")
	writeFile(t, filepath.Join(shipped, "hollama.conf"), "v3\n")
	install()
	if read("hollama.conf") != "mine\n" || read("hollama.conf.default") != "v3\n" {
		t.Fatalf("changed: %q, %q", read("hollama.conf"), read("hollama.conf.default"))
	}
	// Made the same as the bundle's: nothing beside it.
	writeFile(t, filepath.Join(conf, "hollama.conf"), "v3\n")
	install()
	if read("hollama.conf.default") != "<none>" {
		t.Fatalf("the same: %q", read("hollama.conf.default"))
	}
}

func TestAHashIsReadBackAndMatchesOnlyItsPassword(t *testing.T) {
	hash, err := newHash(testPassword, 1000)
	if err != nil {
		t.Fatal(err)
	}
	text := hash.String()
	if !strings.HasPrefix(text, "pbkdf2-sha256$1000$") {
		t.Fatalf("%q", text)
	}
	back, err := parseHash(text + "\n")
	if err != nil {
		t.Fatal(err)
	}
	if !back.matches(testPassword) || back.matches("correct horsf") || back.matches("") {
		t.Fatal("the hash matches the wrong passwords")
	}
	for _, bad := range []string{"", "md5$1$a$b", "pbkdf2-sha256$x$AAAAAAAAAAA$AAAAAAAAAAAAAAAAAAAAAA", "pbkdf2-sha256$10$!$!"} {
		if _, err := parseHash(bad); err == nil {
			t.Errorf("%q was read as a hash", bad)
		}
	}
}

func TestNothingIsServedWithoutAPassword(t *testing.T) {
	f := newFixture(t, "127.0.0.1:1")
	os.Remove(f.password)
	f.now = f.now.Add(time.Hour)
	w := f.get("/", testPassword)
	if w.Code != http.StatusServiceUnavailable || !strings.Contains(w.Body.String(), "elevate hollama-server password") {
		t.Fatalf("%d %q", w.Code, w.Body.String())
	}
	// One that cannot be read says so.
	writeFile(t, f.password, "nonsense\n")
	f.now = f.now.Add(time.Hour)
	if w := f.get("/", testPassword); !strings.Contains(w.Body.String(), "cannot be read") {
		t.Fatalf("%d %q", w.Code, w.Body.String())
	}
}

func TestThePageAsksForItsPassword(t *testing.T) {
	f := newFixture(t, "127.0.0.1:1")
	w := f.get("/", "")
	if w.Code != http.StatusUnauthorized || !strings.HasPrefix(w.Header().Get("WWW-Authenticate"), `Basic realm="Hollama"`) {
		t.Fatalf("%d %v", w.Code, w.Header())
	}
	if w := f.get("/", "wrong password"); w.Code != http.StatusUnauthorized {
		t.Fatalf("a wrong password: %d", w.Code)
	}
	w = f.get("/", testPassword)
	if w.Code != http.StatusOK || w.Body.String() != "<html>Hollama</html>" {
		t.Fatalf("%d %q", w.Code, w.Body.String())
	}
	for name, want := range map[string]string{
		"X-Content-Type-Options": "nosniff",
		"X-Frame-Options":        "DENY",
		"Cache-Control":          "no-cache",
		"Content-Type":           "text/html; charset=utf-8",
	} {
		if got := w.Header().Get(name); got != want {
			t.Errorf("%s: %q, want %q", name, got, want)
		}
	}
	// A new password counts once the file changes, the old one no more.
	f.setPassword("a new password")
	f.now = f.now.Add(2 * time.Second)
	if w := f.get("/", testPassword); w.Code != http.StatusUnauthorized {
		t.Fatalf("the old password: %d", w.Code)
	}
	if w := f.get("/", "a new password"); w.Code != http.StatusOK {
		t.Fatalf("the new password: %d", w.Code)
	}
}

func TestAnAddressWaitsAfterTenWrongPasswords(t *testing.T) {
	f := newFixture(t, "127.0.0.1:1")
	for i := 0; i < wrongPasswordsAllowed; i++ {
		if w := f.get("/", "wrong password"); w.Code != http.StatusUnauthorized {
			t.Fatalf("wrong password %d: %d", i+1, w.Code)
		}
	}
	w := f.get("/", testPassword)
	if w.Code != http.StatusTooManyRequests || w.Header().Get("Retry-After") != "60" {
		t.Fatalf("after ten: %d %v", w.Code, w.Header())
	}
	f.now = f.now.Add(wrongPasswordWait)
	if w := f.get("/", testPassword); w.Code != http.StatusOK {
		t.Fatalf("a minute later: %d", w.Code)
	}
	// Wrong passwords spread over more than a minute do not add up.
	for i := 0; i < 2*wrongPasswordsAllowed; i++ {
		f.now = f.now.Add(10 * time.Second)
		if w := f.get("/", "wrong password"); w.Code != http.StatusUnauthorized {
			t.Fatalf("slow wrong password %d: %d", i+1, w.Code)
		}
	}
}

func TestTheRoutesOfThePageAreItsIndex(t *testing.T) {
	f := newFixture(t, "127.0.0.1:1")
	if w := f.get("/sessions/abc", testPassword); w.Code != http.StatusOK || w.Body.String() != "<html>Hollama</html>" {
		t.Fatalf("a route: %d %q", w.Code, w.Body.String())
	}
	if w := f.get("/_app/immutable/entry/start.old.js", testPassword); w.Code != http.StatusNotFound {
		t.Fatalf("a file of an older build: %d", w.Code)
	}
	if w := f.get("/../../etc/passwd", testPassword); w.Body.String() != "<html>Hollama</html>" {
		t.Fatalf("a path out of the site: %d %q", w.Code, w.Body.String())
	}
	if w := f.get("/index.html.gz", testPassword); w.Body.String() != "<html>Hollama</html>" {
		t.Fatalf("a .gz by its name: %q", w.Body.String())
	}
	w := f.get("/api/metadata", testPassword)
	if w.Header().Get("Content-Type") != "application/json" || !strings.Contains(w.Body.String(), "0.39.0") {
		t.Fatalf("the metadata: %v %q", w.Header(), w.Body.String())
	}
	if got := f.get("/fonts/Inter.woff2", testPassword).Header().Get("Content-Type"); got != "font/woff2" {
		t.Fatalf("a font: %q", got)
	}
}

func TestFilesComeGzippedAndHashedOnesAreKept(t *testing.T) {
	f := newFixture(t, "127.0.0.1:1")
	w := f.get("/", testPassword, "Accept-Encoding", "br, gzip;q=0.8")
	if w.Header().Get("Content-Encoding") != "gzip" || w.Header().Get("Vary") != "Accept-Encoding" {
		t.Fatalf("%v", w.Header())
	}
	body, err := gzip.NewReader(w.Body)
	if err != nil {
		t.Fatal(err)
	}
	if text, _ := io.ReadAll(body); string(text) != "<html>Hollama</html>" {
		t.Fatalf("%q", text)
	}
	if w := f.get("/", testPassword, "Accept-Encoding", "gzip;q=0"); w.Header().Get("Content-Encoding") != "" {
		t.Fatalf("gzip refused: %v", w.Header())
	}
	tag := f.get("/", testPassword).Header().Get("ETag")
	if w := f.get("/", testPassword, "If-None-Match", tag); w.Code != http.StatusNotModified {
		t.Fatalf("the same page: %d", w.Code)
	}
	w = f.get("/_app/immutable/entry/start.abc123.js", testPassword)
	if w.Header().Get("Cache-Control") != "public, max-age=31536000, immutable" ||
		!strings.HasPrefix(w.Header().Get("Content-Type"), "text/javascript") {
		t.Fatalf("%v", w.Header())
	}
}

func TestOllamaGetsTheRequestAsTheServersOwnAndStreamsItsAnswer(t *testing.T) {
	release := make(chan struct{})
	var seen *http.Request
	ollama := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		seen = r
		w.Header().Set("Content-Type", "application/x-ndjson")
		io.WriteString(w, "{\"message\":\"Hel\"}\n")
		w.(http.Flusher).Flush()
		<-release
		io.WriteString(w, "{\"message\":\"lo\",\"done\":true}\n")
	}))
	defer ollama.Close()
	address := strings.TrimPrefix(ollama.URL, "http://")
	f := newFixture(t, address)
	page := httptest.NewServer(f.handler)
	defer page.Close()

	r, _ := http.NewRequest(http.MethodPost, page.URL+"/ollama/api/chat?x=1", strings.NewReader(`{"model":"m"}`))
	r.SetBasicAuth("anyone", testPassword)
	r.Header.Set("Origin", "https://elsewhere.example")
	r.Header.Set("Cookie", "a=b")
	answer, err := http.DefaultClient.Do(r)
	if err != nil {
		t.Fatal(err)
	}
	defer answer.Body.Close()
	lines := bufio.NewReader(answer.Body)
	// The first line comes while Ollama is still answering.
	first, err := lines.ReadString('\n')
	if err != nil || first != "{\"message\":\"Hel\"}\n" {
		t.Fatalf("%q %v", first, err)
	}
	close(release)
	rest, _ := io.ReadAll(lines)
	if string(rest) != "{\"message\":\"lo\",\"done\":true}\n" {
		t.Fatalf("%q", rest)
	}
	if seen.URL.Path != "/api/chat" || seen.URL.RawQuery != "x=1" || seen.Host != address {
		t.Fatalf("Ollama was asked for %s %s by %s", seen.URL.Path, seen.URL.RawQuery, seen.Host)
	}
	for _, name := range []string{"Origin", "Authorization", "Cookie", "Referer"} {
		if seen.Header.Get(name) != "" {
			t.Errorf("Ollama got %s: %q", name, seen.Header.Get(name))
		}
	}

	// Without the password, Ollama is not asked.
	seen = nil
	unasked, err := http.Get(page.URL + "/ollama/api/tags")
	if err != nil {
		t.Fatal(err)
	}
	unasked.Body.Close()
	if unasked.StatusCode != http.StatusUnauthorized || seen != nil {
		t.Fatalf("%d, Ollama asked: %v", unasked.StatusCode, seen != nil)
	}
}

// Ollama's answer may begin before the proxy has passed on all of the
// page's request: the request still reaches Ollama whole, and the answer
// streams to its end. The page server would otherwise read away what is
// left of the request as it sends the answer's headers, and the request to
// Ollama would break off, taking the answer with it. (The proxy reads to
// the end of every request after its last byte, so this could happen to
// any request, if seldom.)
func TestAnAnswerBeforeTheWholeRequestStillStreams(t *testing.T) {
	release := make(chan struct{})
	var released sync.Once
	let := func() { released.Do(func() { close(release) }) }
	got := make(chan string, 1)
	ollama := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		// This Ollama answers before it reads, so its own server must
		// leave the request to it too.
		http.NewResponseController(w).EnableFullDuplex()
		w.Header().Set("Content-Type", "application/x-ndjson")
		io.WriteString(w, "{\"message\":\"Hel\"}\n")
		w.(http.Flusher).Flush()
		body, _ := io.ReadAll(r.Body)
		got <- string(body)
		<-release
		io.WriteString(w, "{\"message\":\"lo\",\"done\":true}\n")
	}))
	defer ollama.Close()
	// Should the test end early, Ollama's answer still ends, so that its
	// server can close.
	defer let()
	f := newFixture(t, strings.TrimPrefix(ollama.URL, "http://"))
	page := httptest.NewServer(f.handler)
	defer page.Close()

	// The request's body comes a moment after its headers.
	body, sender := io.Pipe()
	go func() {
		time.Sleep(50 * time.Millisecond)
		io.WriteString(sender, `{"model":"m"}`)
		sender.Close()
	}()
	r, _ := http.NewRequest(http.MethodPost, page.URL+"/ollama/api/chat", body)
	r.SetBasicAuth("anyone", testPassword)
	client := &http.Client{Timeout: 10 * time.Second}
	answer, err := client.Do(r)
	if err != nil {
		t.Fatal(err)
	}
	defer answer.Body.Close()
	lines := bufio.NewReader(answer.Body)
	if first, err := lines.ReadString('\n'); err != nil || first != "{\"message\":\"Hel\"}\n" {
		t.Fatalf("%q %v", first, err)
	}
	select {
	case request := <-got:
		if request != `{"model":"m"}` {
			t.Fatalf("Ollama got the request %q", request)
		}
	case <-time.After(5 * time.Second):
		t.Fatal("the request never reached Ollama whole")
	}
	let()
	if rest, _ := io.ReadAll(lines); string(rest) != "{\"message\":\"lo\",\"done\":true}\n" {
		t.Fatalf("%q", rest)
	}
}

func TestOllamaNotAnsweringSaysSo(t *testing.T) {
	f := newFixture(t, "127.0.0.1:1")
	w := f.get("/ollama/api/tags", testPassword)
	if w.Code != http.StatusBadGateway || !strings.Contains(w.Body.String(), "is its service running?") {
		t.Fatalf("%d %q", w.Code, w.Body.String())
	}
}

func TestThePasswordCommandWritesTheHashForTheService(t *testing.T) {
	data := t.TempDir()
	run := func(input string) error {
		in, err := os.CreateTemp(t.TempDir(), "in")
		if err != nil {
			t.Fatal(err)
		}
		in.WriteString(input)
		in.Seek(0, io.SeekStart)
		defer in.Close()
		var out bytes.Buffer
		return passwordCommand([]string{"--data", data}, in, &out)
	}
	if err := run("short\nshort\n"); err == nil || !strings.Contains(err.Error(), "8 characters") {
		t.Fatalf("a short password: %v", err)
	}
	if err := run("long enough\nlong enougj\n"); err == nil || !strings.Contains(err.Error(), "differ") {
		t.Fatalf("two passwords: %v", err)
	}
	if _, err := os.Stat(filepath.Join(data, "conf", "password")); !os.IsNotExist(err) {
		t.Fatalf("a password was written: %v", err)
	}
	if err := run("long enough\nlong enough\n"); err != nil {
		t.Fatal(err)
	}
	path := filepath.Join(data, "conf", "password")
	text, err := os.ReadFile(path)
	if err != nil {
		t.Fatal(err)
	}
	hash, err := parseHash(string(text))
	if err != nil || hash.rounds != hashRounds {
		t.Fatalf("%q: %v", text, err)
	}
	if info, _ := os.Stat(path); info.Mode().Perm() != 0o600 {
		t.Fatalf("mode %v", info.Mode())
	}
}

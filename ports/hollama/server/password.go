// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

package main

import (
	"bufio"
	"crypto/pbkdf2"
	"crypto/rand"
	"crypto/sha256"
	"crypto/subtle"
	"encoding/base64"
	"errors"
	"fmt"
	"io"
	"log"
	"os"
	"os/exec"
	"os/signal"
	"path/filepath"
	"strconv"
	"strings"
	"sync"
	"syscall"
	"time"
)

const (
	// The service's data folder, where the password command writes when
	// not told another.
	defaultDataFolder = "/shared/services/io.github.fmaclen.hollama/hollama"
	// PBKDF2 with SHA-256, at the rounds OWASP gives for it.
	hashScheme = "pbkdf2-sha256"
	hashRounds = 600_000
	saltBytes  = 16
	keyBytes   = 32
	// The shortest password the command takes.
	minimumPassword = 8
	// How many hashes are worked out at once: a wrong password costs a
	// hash, and many at once would take every processor.
	hashesAtOnce = 2
)

// A password's hash, as conf/password holds it:
// pbkdf2-sha256$ROUNDS$SALT$KEY, the salt and key in base64.
type passwordHash struct {
	rounds    int
	salt, key []byte
}

// newHash hashes password with a new salt and the given rounds.
func newHash(password string, rounds int) (passwordHash, error) {
	salt := make([]byte, saltBytes)
	if _, err := rand.Read(salt); err != nil {
		return passwordHash{}, err
	}
	key, err := pbkdf2.Key(sha256.New, password, salt, rounds, keyBytes)
	if err != nil {
		return passwordHash{}, err
	}
	return passwordHash{rounds: rounds, salt: salt, key: key}, nil
}

func (h passwordHash) String() string {
	b64 := base64.RawStdEncoding
	return fmt.Sprintf("%s$%d$%s$%s", hashScheme, h.rounds, b64.EncodeToString(h.salt), b64.EncodeToString(h.key))
}

func parseHash(text string) (passwordHash, error) {
	parts := strings.Split(strings.TrimSpace(text), "$")
	if len(parts) != 4 || parts[0] != hashScheme {
		return passwordHash{}, errors.New("not a hash hollama-server password wrote")
	}
	rounds, err := strconv.Atoi(parts[1])
	if err != nil || rounds < 1 || rounds > 100_000_000 {
		return passwordHash{}, errors.New("its rounds are not a number hollama-server takes")
	}
	b64 := base64.RawStdEncoding
	salt, err1 := b64.DecodeString(parts[2])
	key, err2 := b64.DecodeString(parts[3])
	if err1 != nil || err2 != nil || len(salt) < 8 || len(key) < 16 {
		return passwordHash{}, errors.New("its salt or key is not base64 of the right length")
	}
	return passwordHash{rounds: rounds, salt: salt, key: key}, nil
}

func (h passwordHash) matches(password string) bool {
	key, err := pbkdf2.Key(sha256.New, password, h.salt, h.rounds, len(h.key))
	return err == nil && subtle.ConstantTimeCompare(key, h.key) == 1
}

// passwordFile is the service's conf/password, read again when it
// changes, so that a new password counts at once.
type passwordFile struct {
	path string
	// Hashes being worked out, at most hashesAtOnce.
	hashing chan struct{}

	mu sync.Mutex
	// When the file was last looked at, and its time and size then.
	looked     time.Time
	modified   time.Time
	size       int64
	hash       *passwordHash
	unreadable error
	// The SHA-256 of the password that last matched the hash, so that
	// each request of a page does not work the hash out again.
	known    [sha256.Size]byte
	hasKnown bool
}

func newPasswordFile(path string) *passwordFile {
	return &passwordFile{path: path, hashing: make(chan struct{}, hashesAtOnce)}
}

// current gives the hash, nil when there is none, and why not when the
// file is there and cannot be read as one. The file is looked at once a
// second at most.
func (p *passwordFile) current(now time.Time) (*passwordHash, error) {
	p.mu.Lock()
	defer p.mu.Unlock()
	if since := now.Sub(p.looked); !p.looked.IsZero() && since >= 0 && since < time.Second {
		return p.hash, p.unreadable
	}
	p.looked = now
	info, err := os.Stat(p.path)
	if err != nil {
		p.modified, p.size, p.hash, p.hasKnown = time.Time{}, -1, nil, false
		p.unreadable = nil
		if !os.IsNotExist(err) {
			p.unreadable = err
		}
		return p.hash, p.unreadable
	}
	if p.hash != nil && info.ModTime().Equal(p.modified) && info.Size() == p.size {
		return p.hash, nil
	}
	p.modified, p.size, p.hash, p.hasKnown, p.unreadable = info.ModTime(), info.Size(), nil, false, nil
	text, err := os.ReadFile(p.path)
	if err != nil {
		p.unreadable = err
		return nil, err
	}
	hash, err := parseHash(string(text))
	if err != nil {
		p.unreadable = fmt.Errorf("%s: %w", p.path, err)
		return nil, p.unreadable
	}
	p.hash = &hash
	return p.hash, nil
}

// matches says whether password is the one hash was made from.
func (p *passwordFile) matches(hash *passwordHash, password string) bool {
	sum := sha256.Sum256([]byte(password))
	p.mu.Lock()
	known := p.hasKnown && p.hash == hash && subtle.ConstantTimeCompare(sum[:], p.known[:]) == 1
	p.mu.Unlock()
	if known {
		return true
	}
	p.hashing <- struct{}{}
	ok := hash.matches(password)
	<-p.hashing
	if ok {
		p.mu.Lock()
		if p.hash == hash {
			p.known, p.hasKnown = sum, true
		}
		p.mu.Unlock()
	}
	return ok
}

// passwordCommand is "hollama-server password": it asks for a new
// password twice and writes its hash to conf/password in the data folder,
// as a file of the folder's owner, the service's account.
func passwordCommand(args []string, in *os.File, out io.Writer) error {
	data := defaultDataFolder
	switch {
	case len(args) == 0:
	case len(args) == 2 && args[0] == "--data":
		data = args[1]
	default:
		return errors.New("usage: hollama-server password [--data FOLDER]")
	}
	folder, err := os.Stat(data)
	if err != nil {
		return fmt.Errorf("%w: is Hollama's bundle installed?", err)
	}
	owner, ok := folder.Sys().(*syscall.Stat_t)
	if !ok {
		return fmt.Errorf("%s: its owner cannot be read", data)
	}
	reader := bufio.NewReader(in)
	first, err := askPassword(in, reader, out, "New password for Hollama's page: ")
	if err != nil {
		return err
	}
	if len([]rune(first)) < minimumPassword {
		return fmt.Errorf("a password has %d characters or more", minimumPassword)
	}
	second, err := askPassword(in, reader, out, "The same again: ")
	if err != nil {
		return err
	}
	if first != second {
		return errors.New("the two passwords differ; nothing was changed")
	}
	hash, err := newHash(first, hashRounds)
	if err != nil {
		return err
	}
	conf := filepath.Join(data, "conf")
	if err := os.MkdirAll(conf, 0o700); err != nil {
		return err
	}
	path := filepath.Join(conf, "password")
	partial := path + ".partial"
	if err := os.WriteFile(partial, []byte(hash.String()+"\n"), 0o600); err != nil {
		return err
	}
	uid, gid := int(owner.Uid), int(owner.Gid)
	for _, p := range []string{conf, partial} {
		if err := os.Lchown(p, uid, gid); err != nil {
			os.Remove(partial)
			return err
		}
	}
	if err := os.Rename(partial, path); err != nil {
		return err
	}
	fmt.Fprintln(out, "The page asks for the new password from now on.")
	return nil
}

// askPassword asks for a line of in, without showing what is typed when
// in is a terminal, as stty -echo does; reader reads in.
func askPassword(in *os.File, reader *bufio.Reader, out io.Writer, prompt string) (string, error) {
	fmt.Fprint(out, prompt)
	if stty(in, "-echo") != nil {
		// Not a terminal: nothing is shown of what is read, so the line
		// ends here.
		defer fmt.Fprintln(out)
	} else {
		stop := make(chan os.Signal, 1)
		signal.Notify(stop, os.Interrupt, syscall.SIGTERM)
		done := make(chan struct{})
		go func() {
			select {
			case <-stop:
				stty(in, "echo")
				fmt.Fprintln(out)
				os.Exit(130)
			case <-done:
			}
		}()
		defer func() {
			close(done)
			signal.Stop(stop)
			stty(in, "echo")
			fmt.Fprintln(out)
		}()
	}
	line, err := reader.ReadString('\n')
	if err != nil && (err != io.EOF || line == "") {
		if err == io.EOF {
			return "", errors.New("no password was given")
		}
		return "", err
	}
	return strings.TrimRight(line, "\r\n"), nil
}

// stty runs stty with arg on the terminal in, failing when in is not one.
func stty(in *os.File, arg string) error {
	cmd := exec.Command("stty", arg)
	cmd.Stdin = in
	return cmd.Run()
}

// logOnce logs a message the first time it is given, and not again until
// another is.
type logOnce struct {
	mu   sync.Mutex
	last string
}

func (l *logOnce) printf(format string, args ...any) {
	text := fmt.Sprintf(format, args...)
	l.mu.Lock()
	defer l.mu.Unlock()
	if text != l.last {
		l.last = text
		log.Print(text)
	}
}

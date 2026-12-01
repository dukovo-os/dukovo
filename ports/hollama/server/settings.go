// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

package main

import (
	"bufio"
	"bytes"
	"fmt"
	"net"
	"os"
	"path/filepath"
	"strings"
)

// The settings of hollama.conf.
type settings struct {
	// Ollama's API, as host:port, which /ollama/ passes requests on to.
	ollama string
	// The name of the certificate to serve HTTPS with, of those Spark
	// copies into CERTIFICATES_DIRECTORY; HTTP when it has none by it.
	certificate string
}

func defaultSettings() settings {
	return settings{ollama: "127.0.0.1:11434", certificate: "this-machine"}
}

// readSettings reads the file at path: lines of "name = value", empty
// lines and comments that start with #. A name it does not know, or an
// address that is not host:port, is an error, so that a typing mistake
// stops the start and the log says where.
func readSettings(path string) (settings, error) {
	s := defaultSettings()
	text, err := os.ReadFile(path)
	if err != nil {
		return s, err
	}
	scanner := bufio.NewScanner(bytes.NewReader(text))
	for n := 1; scanner.Scan(); n++ {
		line := strings.TrimSpace(scanner.Text())
		if line == "" || strings.HasPrefix(line, "#") {
			continue
		}
		name, value, ok := strings.Cut(line, "=")
		if !ok {
			return s, fmt.Errorf("%s line %d: not a comment or name = value", path, n)
		}
		name, value = strings.TrimSpace(name), strings.TrimSpace(value)
		switch name {
		case "ollama":
			if _, port, err := net.SplitHostPort(value); err != nil || port == "" {
				return s, fmt.Errorf("%s line %d: ollama is %q, not an address and port such as 127.0.0.1:11434", path, n, value)
			}
			s.ollama = value
		case "certificate":
			if strings.ContainsAny(value, "/\\") || value == "." || value == ".." {
				return s, fmt.Errorf("%s line %d: certificate is %q, not a certificate's name", path, n, value)
			}
			s.certificate = value
		default:
			return s, fmt.Errorf("%s line %d: %s is not a setting of hollama-server's", path, n, name)
		}
	}
	return s, scanner.Err()
}

// installSettings copies the settings the bundle brings, the files of
// shipped, into conf, the service's own folder of settings, as Dukovo's
// services do (ADR 0386): the first start copies each; after that, a file
// the administrator has not changed takes the bundle's new version, and a
// changed one stays, with the bundle's version written beside it as
// NAME.default. conf/.bundle keeps what the bundle brought last, to tell
// a change from an older version of the bundle's file.
func installSettings(shipped, conf string) error {
	last := filepath.Join(conf, ".bundle")
	if err := os.MkdirAll(last, 0o700); err != nil {
		return err
	}
	entries, err := os.ReadDir(shipped)
	if err != nil {
		return err
	}
	for _, entry := range entries {
		if !entry.Type().IsRegular() {
			continue
		}
		name := entry.Name()
		bundle, err := os.ReadFile(filepath.Join(shipped, name))
		if err != nil {
			return err
		}
		file := filepath.Join(conf, name)
		if err := installSetting(file, bundle, filepath.Join(last, name)); err != nil {
			return err
		}
		if err := replaceFile(filepath.Join(last, name), bundle); err != nil {
			return err
		}
	}
	return nil
}

// installSetting brings file, a file of settings, to the bundle's
// version, bundle, unless the administrator changed it from what the
// bundle brought last, the file last; then the bundle's version goes
// beside it as NAME.default.
func installSetting(file string, bundle []byte, last string) error {
	mine, err := os.ReadFile(file)
	if err != nil && !os.IsNotExist(err) {
		return err
	}
	if err == nil && !bytes.Equal(mine, bundle) {
		before, readErr := os.ReadFile(last)
		if readErr != nil || !bytes.Equal(before, mine) {
			return replaceFile(file+".default", bundle)
		}
	}
	// Missing, the same, or unchanged since the bundle wrote it: the
	// bundle's version, with no NAME.default beside it.
	if err != nil || !bytes.Equal(mine, bundle) {
		if err := replaceFile(file, bundle); err != nil {
			return err
		}
	}
	if err := os.Remove(file + ".default"); err != nil && !os.IsNotExist(err) {
		return err
	}
	return nil
}

// replaceFile writes text to path as a file of the account's, mode 0600,
// through a new file renamed over it, so that a reader sees the old file
// or the new one.
func replaceFile(path string, text []byte) error {
	partial := path + ".partial"
	if err := os.WriteFile(partial, text, 0o600); err != nil {
		return err
	}
	if err := os.Chmod(partial, 0o600); err != nil {
		return err
	}
	return os.Rename(partial, path)
}

// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// hollama-server serves Hollama's chat page from the bundle and passes the
// page's requests for Ollama on to Ollama's API, behind a password, over
// HTTPS once the service is given a certificate (ADR 0906).
//
// "hollama-server serve" is the bundle's service. It runs in its data
// folder ($HOME), takes the socket Spark holds for it (LISTEN_FDS), and
// keeps its settings in $HOME/conf. "hollama-server password" sets the
// password, as a PBKDF2 hash in the service's conf/password.
package main

import (
	"fmt"
	"io"
	"os"
)

func main() {
	args := os.Args[1:]
	if len(args) == 0 {
		usage(os.Stderr)
		os.Exit(2)
	}
	var err error
	switch args[0] {
	case "serve":
		if len(args) != 1 {
			usage(os.Stderr)
			os.Exit(2)
		}
		err = serve()
	case "password":
		err = passwordCommand(args[1:], os.Stdin, os.Stderr)
	case "-h", "--help", "help":
		usage(os.Stdout)
		return
	default:
		usage(os.Stderr)
		os.Exit(2)
	}
	if err != nil {
		fmt.Fprintf(os.Stderr, "hollama-server: %v\n", err)
		os.Exit(1)
	}
}

func usage(w io.Writer) {
	fmt.Fprint(w, `usage: hollama-server serve
       hollama-server password [--data FOLDER]

serve     serves Hollama's chat page, as the service of its bundle
password  sets the page's password, asking for it twice
`)
}

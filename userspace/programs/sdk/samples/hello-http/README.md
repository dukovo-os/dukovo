# Hello HTTP

A small HTTP service that says hello and answers `/health`, for the programs
that watch it. It listens on port 8080, or the port `PORT` names, and reads no
more of a request than its head.

```
dukovo run
dukovo test
```

While it runs, `http://localhost:8080/health` answers on that Dukovo. Other
computers reach it once it is installed, as its `bundle.toml` names the port:
the firewall keeps what `dukovo run` starts for the machine it runs on.

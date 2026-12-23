# Hello HTTP

A small HTTP service that says hello and answers `/health`, for the programs
that watch it. It listens on port 8080, or the port `PORT` names, and reads no
more of a request than its head.

```
dukovo run
curl http://MACHINE:8080/health
dukovo test
```

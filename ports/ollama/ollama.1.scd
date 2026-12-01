ollama(1) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

ollama - download and run large language models on this machine

# SYNOPSIS

*ollama* *run* _model_ [_prompt_]

*ollama* *pull* | *show* | *stop* | *rm* _model_

*ollama* *list* | *ps*

*ollama* *serve*

# DESCRIPTION

*ollama* talks to Ollama's server, which downloads models from
ollama.com and runs them, answering its API on port 11434. Models run on
the processor, with the code of ggml, the library llama.cpp is built on,
for the best level of the x86-64 instruction set the processor has
(AVX2, AVX-512 and the rest); not on a GPU. A model needs about its
download's size in memory, and more for a long context.

It comes in the bundle *com.ollama.ollama* of the Dukovo catalog, and
runs with the access of whoever runs it. The bundle's service, *ollama*,
is the machine's server: an administrator turns it on with

	elevate service ollama enable

after which every account's *ollama* talks to it. Its models are in its
data folder, _/shared/services/com.ollama.ollama/ollama/models_, and its
settings in _conf/ollama.conf_ beside them, which says what each does.
Without the service, *ollama serve* runs a server of your own, with its
models in _~/.ollama/models_.

# COMMANDS

*run* _model_ [_prompt_]
	Answer _prompt_, or one prompt after another typed at it, with
	_model_, which it downloads first if the server has not. */?* lists
	what may be typed instead of a prompt, and */bye* ends.

*pull* _model_
	Download _model_, such as *llama3.2* or *qwen3:8b*, from ollama.com.

*list*, *ps*
	The models the server has, and those loaded now, with the memory
	each takes.

*show* _model_
	A model's details: its architecture, parameters, context length,
	license and template.

*stop* _model_
	Unload _model_ now rather than when it has not been used for five
	minutes.

*rm* _model_ [_model_...]
	Remove models from the server.

*cp* _source_ _destination_, *create* _model_ *-f* _Modelfile_
	Copy a model under another name, or make one from a Modelfile, a
	model with its own system prompt and parameters.

*serve*
	Run a server, in the foreground. *ollama serve --help* lists the
	settings it reads from the environment.

*ollama* _command_ *--help* gives each command's options.

# ENVIRONMENT

*OLLAMA_HOST*
	The server to talk to, or for *serve* the address to listen on:
	_127.0.0.1:11434_ unless set.

# SEE ALSO

*service*(8), *log*(1), <https://docs.ollama.com>

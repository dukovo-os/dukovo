// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The module `probe_missing` of the `python` boot test, which cannot be
// imported: it needs libnothere.so, which no folder holds (nothere.h of the
// posix test `dynamic`, whose stub the module is linked against). Python
// answers its import with an ImportError that names the library, and goes on.

#define Py_LIMITED_API 0x030c0000
#include <Python.h>

#include "nothere.h"

// probe_missing.answer(): what the missing library says.
static PyObject *answer(PyObject *self, PyObject *unused) {
	(void)self;
	(void)unused;
	return PyLong_FromLong(nothere_answer());
}

static PyMethodDef methods[] = {
	{"answer", answer, METH_NOARGS, NULL},
	{NULL, NULL, 0, NULL},
};

static struct PyModuleDef module = {
	.m_base = PyModuleDef_HEAD_INIT,
	.m_name = "probe_missing",
	.m_size = -1,
	.m_methods = methods,
};

PyMODINIT_FUNC PyInit_probe_missing(void) {
	return PyModule_Create(&module);
}

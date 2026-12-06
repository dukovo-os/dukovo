// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The module `probe` of the `python` boot test: a module of Python's stable
// ABI (Python 3.12 and later), so that one build serves both lines. It calls
// into the interpreter, which exports the functions it uses to a module that
// links none of Python's, as Linux's interpreters do.

#define Py_LIMITED_API 0x030c0000
#include <Python.h>

// probe.answer(number): six times the number, as the interpreter's integer.
static PyObject *answer(PyObject *self, PyObject *args) {
	(void)self;
	long number;
	if(!PyArg_ParseTuple(args, "l", &number))
		return NULL;
	return PyLong_FromLong(number * 6);
}

// probe.version(): the version text of the interpreter that imported it.
static PyObject *version(PyObject *self, PyObject *unused) {
	(void)self;
	(void)unused;
	return PyUnicode_FromString(Py_GetVersion());
}

static PyMethodDef methods[] = {
	{"answer", answer, METH_VARARGS, NULL},
	{"version", version, METH_NOARGS, NULL},
	{NULL, NULL, 0, NULL},
};

static struct PyModuleDef module = {
	.m_base = PyModuleDef_HEAD_INIT,
	.m_name = "probe",
	.m_size = -1,
	.m_methods = methods,
};

PyMODINIT_FUNC PyInit_probe(void) {
	return PyModule_Create(&module);
}

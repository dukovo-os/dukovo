// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The module `_same` of the packages `probe_a` and `probe_b` of the `python`
// boot test, built twice from this file with LETTER set to "a" and to "b":
// two files of one file name, which Python opens by their paths, and which
// answer differently.

#define Py_LIMITED_API 0x030c0000
#include <Python.h>

// probe_<letter>._same.which(): the letter of the package the file is in.
static PyObject *which(PyObject *self, PyObject *unused) {
	(void)self;
	(void)unused;
	return PyUnicode_FromString(LETTER);
}

static PyMethodDef methods[] = {
	{"which", which, METH_NOARGS, NULL},
	{NULL, NULL, 0, NULL},
};

static struct PyModuleDef module = {
	.m_base = PyModuleDef_HEAD_INIT,
	.m_name = "probe_" LETTER "._same",
	.m_size = -1,
	.m_methods = methods,
};

PyMODINIT_FUNC PyInit__same(void) {
	return PyModule_Create(&module);
}

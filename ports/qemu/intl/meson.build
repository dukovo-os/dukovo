# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# gettext's calls for GLib, which will not build without them: Dukovo's C
# library has none, and its programs have no translations to look up.
project('proxy-libintl', 'c', version: '0.5')

intl_dep = declare_dependency(
  include_directories: include_directories('.'),
  link_with: static_library('intl', 'libintl.c', install: true),
)
install_headers('libintl.h')

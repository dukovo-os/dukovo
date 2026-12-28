# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

bag-things = { $count ->
        [one] One thing
       *[other] { $count } things
    }
bag-add-socks = Add socks
# The box of one thing, by its name.
bag-pack = { $thing }
    .title = Pack

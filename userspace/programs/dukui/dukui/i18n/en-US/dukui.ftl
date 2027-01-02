# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# DukUI's own messages. Every ID begins with `dukui-`, a prefix that no app
# or library may use (dukui-reserved(7)).

dukui-no-answer = No answer came.
dukui-task-stopped = The task was stopped.
dukui-connection-ended = The connection ended.
dukui-refused-not-scriptable = This command is not open to scripts or clients.
dukui-refused-undeclared = This chain did not declare { $identifier }, which a command in it uses.
dukui-refused-local = This command keeps what it does in the app, so nothing it sets going may use { $identifier }.
dukui-refused-stricter = This command needs a yes of its own from the person, who was asked about another one.
dukui-refused-change = This command changes the app's data, and the one that reached it may change only what a window shows.
dukui-refused-marked = The person did not allow { $identifier } for this chain.
dukui-refused-unknown = No one can say for whom { $identifier } is used here.
dukui-refused-out-of-range = The value is outside the range this accepts.
dukui-refused-permission = The app has no permission for this, and only the person can give it. Ask them to do this in the app themselves: the system asks them just after they press something there. If it does not, they can allow it in Settings.
dukui-refused-open-settings = Settings opens only for what the person does in the app.
dukui-refused-open-manual = The manual opens only for what the person does in the app.
dukui-refused-open-tool = A tool of the system opens only for what the person does in the app.
dukui-refused-show-in-folder = A file is shown in its folder only for what the person does in the app.
dukui-refused-capture = Only the person can have the screen captured. Ask them to start it in the app themselves.
dukui-refused-terminal = Only the person can open Terminal or put a line in it. Ask them to do it in the app themselves.

# The standard commands' labels (section 9.6), which an app's standard command takes.

dukui-standard-app-quit = Quit
dukui-standard-app-new-window = New Window
dukui-standard-app-close = Close
dukui-standard-app-preferences = Preferences
dukui-standard-app-about = About
dukui-standard-app-help = Help
dukui-standard-app-show-shortcuts = Show Keyboard Shortcuts
dukui-standard-app-restart = Restart
dukui-standard-file-new = New
dukui-standard-file-open = Open
dukui-standard-file-open-recent = Open Recent
dukui-standard-file-save = Save
dukui-standard-file-save-as = Save As
dukui-standard-file-move-to = Move To
dukui-standard-file-revert = Revert
dukui-standard-file-import = Import
dukui-standard-file-export = Export
dukui-standard-file-print = Print or Save as PDF…
dukui-standard-file-share = Share
dukui-standard-edit-undo = Undo
dukui-standard-edit-redo = Redo
dukui-standard-edit-cut = Cut
dukui-standard-edit-copy = Copy
dukui-standard-edit-paste = Paste
dukui-standard-edit-paste-as-text = Paste as Text
dukui-standard-edit-delete = Delete
dukui-standard-edit-duplicate = Duplicate
dukui-standard-edit-select-all = Select All
dukui-standard-edit-select-none = Select None
dukui-standard-edit-find = Find
dukui-standard-edit-find-next = Find Next
dukui-standard-edit-find-previous = Find Previous
dukui-standard-edit-replace = Replace
dukui-standard-edit-rename = Rename
dukui-standard-edit-emoji-and-symbols = Emoji & Symbols
dukui-standard-view-zoom-in = Zoom In
dukui-standard-view-zoom-out = Zoom Out
dukui-standard-view-zoom-reset = Actual Size
dukui-standard-view-refresh = Refresh
dukui-standard-view-stop-loading = Stop Loading
dukui-standard-view-full-screen = Full Screen
dukui-standard-view-picture-in-picture = Picture in Picture
dukui-standard-view-toggle-sidebar = Toggle Sidebar
dukui-standard-navigate-back = Back
dukui-standard-navigate-forward = Forward
dukui-standard-navigate-up = Up
dukui-standard-navigate-home = Home
dukui-standard-object-properties = Properties
dukui-standard-window-minimize = Minimize
dukui-standard-window-maximize = Maximize
dukui-standard-window-close-all = Close All
dukui-standard-window-new-tab = New Tab
dukui-standard-window-show-next-tab = Show Next Tab
dukui-standard-window-show-previous-tab = Show Previous Tab
dukui-standard-window-move-tab-to-new-window = Move Tab to New Window
dukui-standard-window-merge-all-windows = Merge All Windows
dukui-standard-format-bold = Bold
dukui-standard-format-italic = Italic
dukui-standard-format-underline = Underline
dukui-standard-format-strikethrough = Strikethrough
dukui-standard-format-code = Code
dukui-standard-format-link = Link
dukui-standard-format-text-color = Text Color
dukui-standard-format-style = Style
dukui-standard-format-heading = Heading
dukui-standard-format-list = List
dukui-standard-format-quote = Quote
dukui-standard-format-code-block = Code Block
dukui-standard-format-indent = Indent
dukui-standard-format-outdent = Outdent
dukui-standard-format-clear-formatting = Clear Formatting
dukui-standard-code-go-to-line = Go to Line
dukui-standard-code-go-to-definition = Go to Definition
dukui-standard-code-show-completions = Show Completions
dukui-standard-code-toggle-comment = Toggle Comment
dukui-standard-code-fold = Fold
dukui-standard-code-unfold = Unfold
dukui-standard-code-fold-all = Fold All
dukui-standard-code-unfold-all = Unfold All
dukui-standard-code-add-cursor-above = Add Cursor Above
dukui-standard-code-add-cursor-below = Add Cursor Below
dukui-standard-code-add-next-match = Add Next Match
dukui-standard-code-move-line-up = Move Line Up
dukui-standard-code-move-line-down = Move Line Down
dukui-standard-code-delete-line = Delete Line
dukui-standard-code-next-problem = Next Problem
dukui-standard-code-previous-problem = Previous Problem
dukui-standard-code-next-change = Next Change
dukui-standard-code-previous-change = Previous Change
dukui-standard-code-show-details = Show Details
dukui-standard-media-play = Play
dukui-standard-media-pause = Pause
dukui-standard-media-play-pause = Play/Pause
dukui-standard-media-stop = Stop
dukui-standard-media-next = Next
dukui-standard-media-previous = Previous
dukui-standard-media-seek = Seek
dukui-standard-media-skip-forward = Skip Forward
dukui-standard-media-skip-back = Skip Back
dukui-standard-media-set-volume = Set Volume
dukui-standard-media-set-rate = Set Speed
dukui-standard-media-set-muted = Mute
dukui-standard-media-set-loop = Loop
dukui-standard-media-set-shuffle = Shuffle
dukui-standard-media-set-shuffle-order = Set Shuffle Order
dukui-standard-media-set-pause-at-end = Pause at End
dukui-standard-media-set-captions = Captions
dukui-standard-media-set-audio-track = Audio Track
dukui-standard-media-set-queue = Set Queue
dukui-standard-media-insert-in-queue = Add to Queue
dukui-standard-media-move-in-queue = Move in Queue
dukui-standard-media-remove-from-queue = Remove from Queue
dukui-standard-media-play-item = Play Item
dukui-standard-media-set-effect = Set Effect
dukui-standard-media-choose-output = Choose Output

# The command palette (section 20.5).

dukui-palette-title = Command Palette
dukui-palette-search = Search commands
dukui-palette-placeholder = Type a command
dukui-palette-results = Commands
dukui-palette-none = No command matches.
dukui-palette-unavailable = This command cannot run right now.
dukui-palette-choice = { $name }: { $choice }

# A pager and a shelf (section 11.6): the page shown, and the buttons that
# turn to the one before and the next.

dukui-pager-place = Page { $page } of { $count }
dukui-turn-back = Previous
dukui-turn-on = Next

# Why Zoom In, Zoom Out and Actual Size change nothing over a picture or
# a map that one looks at more closely.

dukui-zoom-closest = It can't be shown any larger.
dukui-zoom-farthest = It can't be shown any smaller.
dukui-zoom-fitted = It already shows at this size.

# The frame around the part of a picture to keep: its size in pixels, and its
# four edges, which the screen reader moves.

dukui-crop-size = { $width } by { $height }
dukui-crop-left = Left edge
dukui-crop-top = Top edge
dukui-crop-right = Right edge
dukui-crop-bottom = Bottom edge

# The window that lists every shortcut (section 9.6).

dukui-shortcuts-title = Keyboard Shortcuts
dukui-shortcuts-search = Search shortcuts
dukui-shortcuts-placeholder = Type to search the shortcuts
dukui-shortcuts-none = No shortcut matches.
dukui-shortcuts-gamepad = Controller: { $buttons }
dukui-shortcuts-group-app = App
dukui-shortcuts-group-file = File
dukui-shortcuts-group-edit = Edit
dukui-shortcuts-group-view = View
dukui-shortcuts-group-navigate = Navigate
dukui-shortcuts-group-object = Object
dukui-shortcuts-group-window = Window
dukui-shortcuts-group-format = Format
dukui-shortcuts-group-code = Code
dukui-shortcuts-group-media = Media
# The clipboard (section 16.5).
dukui-clipboard-nothing-to-paste = There is nothing on the clipboard that can be pasted here.
# A key that does nothing while the focus is in a text (section 9.6).
dukui-keys-while-typing = That key does nothing here while you type.
# Undo and redo (section 9.10).
dukui-undo-nothing-to-undo = There is nothing to undo.
dukui-undo-nothing-to-redo = There is nothing to redo.
# Shown when a command that moves between tabs cannot run.
dukui-tabs-only-one = This window has no other tabs.
# Shown when Merge All Windows cannot run.
dukui-tabs-none-to-merge = No other window can join this one as a tab.
dukui-undo-named = Undo { $step }
dukui-redo-named = Redo { $step }
# A step that an AI client's call left, by the client's name.
dukui-undo-by-client = { $step }, by { $client }
dukui-undo-gone = { $step } can no longer be undone: { $reason }

# Numbers, dates, lists and sizes (section 14.3). A language's translation
# changes the words around a value; ICU4X gives the value its form.
dukui-format-number = { NUMBER($value) }
dukui-format-percent = { NUMBER($value, style: "percent") }
dukui-format-size-byte = { $value ->
    [one] { NUMBER($value) } byte
   *[other] { NUMBER($value) } bytes
}
dukui-format-size-kilobyte = { NUMBER($value, maximumFractionDigits: 1) } KB
dukui-format-size-megabyte = { NUMBER($value, maximumFractionDigits: 1) } MB
dukui-format-size-gigabyte = { NUMBER($value, maximumFractionDigits: 1) } GB
dukui-format-size-terabyte = { NUMBER($value, maximumFractionDigits: 1) } TB
dukui-format-size-petabyte = { NUMBER($value, maximumFractionDigits: 1) } PB
# The same in steps of 1,024, for a person who chose to count so.
dukui-format-size-kibibyte = { NUMBER($value, maximumFractionDigits: 1) } KiB
dukui-format-size-mebibyte = { NUMBER($value, maximumFractionDigits: 1) } MiB
dukui-format-size-gibibyte = { NUMBER($value, maximumFractionDigits: 1) } GiB
dukui-format-size-tebibyte = { NUMBER($value, maximumFractionDigits: 1) } TiB
dukui-format-size-pebibyte = { NUMBER($value, maximumFractionDigits: 1) } PiB
# An amount of money: the function puts the sign where the language has it.
dukui-format-currency = { CURRENCY($amount) }
# When something was, beside today.
dukui-format-when-today = Today, { $time }
dukui-format-when-yesterday = Yesterday, { $time }
dukui-format-today = Today
dukui-format-yesterday = Yesterday

# Measures (format::measure): the number, then each unit, short and in words.
dukui-measure-number = { $places ->
    [0] { NUMBER($value, maximumFractionDigits: 0) }
    [1] { NUMBER($value, minimumFractionDigits: 1, maximumFractionDigits: 1) }
    [2] { NUMBER($value, minimumFractionDigits: 2, maximumFractionDigits: 2) }
    [3] { NUMBER($value, minimumFractionDigits: 3, maximumFractionDigits: 3) }
    [4] { NUMBER($value, minimumFractionDigits: 4, maximumFractionDigits: 4) }
    [5] { NUMBER($value, minimumFractionDigits: 5, maximumFractionDigits: 5) }
    [6] { NUMBER($value, minimumFractionDigits: 6, maximumFractionDigits: 6) }
   *[meaningful] { NUMBER($value, maximumFractionDigits: 10) }
}
dukui-measure-millimeter = { $number } mm
dukui-measure-millimeter-long = { $value ->
    [one] { $number } millimeter
   *[other] { $number } millimeters
}
dukui-measure-centimeter = { $number } cm
dukui-measure-centimeter-long = { $value ->
    [one] { $number } centimeter
   *[other] { $number } centimeters
}
dukui-measure-meter = { $number } m
dukui-measure-meter-long = { $value ->
    [one] { $number } meter
   *[other] { $number } meters
}
dukui-measure-kilometer = { $number } km
dukui-measure-kilometer-long = { $value ->
    [one] { $number } kilometer
   *[other] { $number } kilometers
}
dukui-measure-inch = { $number } in
dukui-measure-inch-long = { $value ->
    [one] { $number } inch
   *[other] { $number } inches
}
dukui-measure-foot = { $number } ft
dukui-measure-foot-long = { $value ->
    [one] { $number } foot
   *[other] { $number } feet
}
dukui-measure-yard = { $number } yd
dukui-measure-yard-long = { $value ->
    [one] { $number } yard
   *[other] { $number } yards
}
dukui-measure-mile = { $number } mi
dukui-measure-mile-long = { $value ->
    [one] { $number } mile
   *[other] { $number } miles
}
dukui-measure-square-centimeter = { $number } cm²
dukui-measure-square-centimeter-long = { $value ->
    [one] { $number } square centimeter
   *[other] { $number } square centimeters
}
dukui-measure-square-meter = { $number } m²
dukui-measure-square-meter-long = { $value ->
    [one] { $number } square meter
   *[other] { $number } square meters
}
dukui-measure-hectare = { $number } ha
dukui-measure-hectare-long = { $value ->
    [one] { $number } hectare
   *[other] { $number } hectares
}
dukui-measure-square-kilometer = { $number } km²
dukui-measure-square-kilometer-long = { $value ->
    [one] { $number } square kilometer
   *[other] { $number } square kilometers
}
dukui-measure-square-inch = { $number } sq in
dukui-measure-square-inch-long = { $value ->
    [one] { $number } square inch
   *[other] { $number } square inches
}
dukui-measure-square-foot = { $number } sq ft
dukui-measure-square-foot-long = { $value ->
    [one] { $number } square foot
   *[other] { $number } square feet
}
dukui-measure-acre = { $number } ac
dukui-measure-acre-long = { $value ->
    [one] { $number } acre
   *[other] { $number } acres
}
dukui-measure-square-mile = { $number } sq mi
dukui-measure-square-mile-long = { $value ->
    [one] { $number } square mile
   *[other] { $number } square miles
}
dukui-measure-milliliter = { $number } mL
dukui-measure-milliliter-long = { $value ->
    [one] { $number } milliliter
   *[other] { $number } milliliters
}
dukui-measure-liter = { $number } L
dukui-measure-liter-long = { $value ->
    [one] { $number } liter
   *[other] { $number } liters
}
dukui-measure-cubic-meter = { $number } m³
dukui-measure-cubic-meter-long = { $value ->
    [one] { $number } cubic meter
   *[other] { $number } cubic meters
}
dukui-measure-cubic-foot = { $number } cu ft
dukui-measure-cubic-foot-long = { $value ->
    [one] { $number } cubic foot
   *[other] { $number } cubic feet
}
dukui-measure-fluid-ounce = { $number } fl oz
dukui-measure-fluid-ounce-long = { $value ->
    [one] { $number } fluid ounce
   *[other] { $number } fluid ounces
}
dukui-measure-cup = { $value ->
    [one] { $number } cup
   *[other] { $number } cups
}
dukui-measure-cup-long = { $value ->
    [one] { $number } cup
   *[other] { $number } cups
}
dukui-measure-pint = { $number } pt
dukui-measure-pint-long = { $value ->
    [one] { $number } pint
   *[other] { $number } pints
}
dukui-measure-gallon = { $number } gal
dukui-measure-gallon-long = { $value ->
    [one] { $number } gallon
   *[other] { $number } gallons
}
dukui-measure-imperial-fluid-ounce = { $number } fl oz
dukui-measure-imperial-fluid-ounce-long = { $value ->
    [one] { $number } imperial fluid ounce
   *[other] { $number } imperial fluid ounces
}
dukui-measure-imperial-pint = { $number } pt
dukui-measure-imperial-pint-long = { $value ->
    [one] { $number } imperial pint
   *[other] { $number } imperial pints
}
dukui-measure-imperial-gallon = { $number } gal
dukui-measure-imperial-gallon-long = { $value ->
    [one] { $number } imperial gallon
   *[other] { $number } imperial gallons
}
dukui-measure-milligram = { $number } mg
dukui-measure-milligram-long = { $value ->
    [one] { $number } milligram
   *[other] { $number } milligrams
}
dukui-measure-gram = { $number } g
dukui-measure-gram-long = { $value ->
    [one] { $number } gram
   *[other] { $number } grams
}
dukui-measure-kilogram = { $number } kg
dukui-measure-kilogram-long = { $value ->
    [one] { $number } kilogram
   *[other] { $number } kilograms
}
dukui-measure-tonne = { $number } t
dukui-measure-tonne-long = { $value ->
    [one] { $number } tonne
   *[other] { $number } tonnes
}
dukui-measure-ounce = { $number } oz
dukui-measure-ounce-long = { $value ->
    [one] { $number } ounce
   *[other] { $number } ounces
}
dukui-measure-pound = { $number } lb
dukui-measure-pound-long = { $value ->
    [one] { $number } pound
   *[other] { $number } pounds
}
dukui-measure-stone = { $number } st
dukui-measure-stone-long = { $number } stone
dukui-measure-celsius = { $number } °C
dukui-measure-celsius-long = { $value ->
    [one] { $number } degree Celsius
   *[other] { $number } degrees Celsius
}
dukui-measure-fahrenheit = { $number } °F
dukui-measure-fahrenheit-long = { $value ->
    [one] { $number } degree Fahrenheit
   *[other] { $number } degrees Fahrenheit
}
dukui-measure-kelvin = { $number } K
dukui-measure-kelvin-long = { $value ->
    [one] { $number } kelvin
   *[other] { $number } kelvins
}
dukui-measure-meter-per-second = { $number } m/s
dukui-measure-meter-per-second-long = { $value ->
    [one] { $number } meter per second
   *[other] { $number } meters per second
}
dukui-measure-kilometer-per-hour = { $number } km/h
dukui-measure-kilometer-per-hour-long = { $value ->
    [one] { $number } kilometer per hour
   *[other] { $number } kilometers per hour
}
dukui-measure-mile-per-hour = { $number } mph
dukui-measure-mile-per-hour-long = { $value ->
    [one] { $number } mile per hour
   *[other] { $number } miles per hour
}
dukui-measure-knot = { $number } kn
dukui-measure-knot-long = { $value ->
    [one] { $number } knot
   *[other] { $number } knots
}
dukui-measure-joule = { $number } J
dukui-measure-joule-long = { $value ->
    [one] { $number } joule
   *[other] { $number } joules
}
dukui-measure-kilojoule = { $number } kJ
dukui-measure-kilojoule-long = { $value ->
    [one] { $number } kilojoule
   *[other] { $number } kilojoules
}
dukui-measure-kilocalorie = { $number } kcal
dukui-measure-kilocalorie-long = { $value ->
    [one] { $number } kilocalorie
   *[other] { $number } kilocalories
}
dukui-measure-watt-hour = { $number } Wh
dukui-measure-watt-hour-long = { $value ->
    [one] { $number } watt-hour
   *[other] { $number } watt-hours
}
dukui-measure-kilowatt-hour = { $number } kWh
dukui-measure-kilowatt-hour-long = { $value ->
    [one] { $number } kilowatt-hour
   *[other] { $number } kilowatt-hours
}
dukui-measure-watt = { $number } W
dukui-measure-watt-long = { $value ->
    [one] { $number } watt
   *[other] { $number } watts
}
dukui-measure-kilowatt = { $number } kW
dukui-measure-kilowatt-long = { $value ->
    [one] { $number } kilowatt
   *[other] { $number } kilowatts
}
dukui-measure-megawatt = { $number } MW
dukui-measure-megawatt-long = { $value ->
    [one] { $number } megawatt
   *[other] { $number } megawatts
}
dukui-measure-hectopascal = { $number } hPa
dukui-measure-hectopascal-long = { $value ->
    [one] { $number } hectopascal
   *[other] { $number } hectopascals
}
dukui-measure-kilopascal = { $number } kPa
dukui-measure-kilopascal-long = { $value ->
    [one] { $number } kilopascal
   *[other] { $number } kilopascals
}
dukui-measure-bar = { $number } bar
dukui-measure-bar-long = { $value ->
    [one] { $number } bar
   *[other] { $number } bars
}
dukui-measure-pound-per-square-inch = { $number } psi
dukui-measure-pound-per-square-inch-long = { $value ->
    [one] { $number } pound per square inch
   *[other] { $number } pounds per square inch
}
dukui-measure-inch-of-mercury = { $number } inHg
dukui-measure-inch-of-mercury-long = { $value ->
    [one] { $number } inch of mercury
   *[other] { $number } inches of mercury
}
dukui-measure-hertz = { $number } Hz
dukui-measure-hertz-long = { $number } hertz
dukui-measure-kilohertz = { $number } kHz
dukui-measure-kilohertz-long = { $number } kilohertz
dukui-measure-megahertz = { $number } MHz
dukui-measure-megahertz-long = { $number } megahertz
dukui-measure-gigahertz = { $number } GHz
dukui-measure-gigahertz-long = { $number } gigahertz
dukui-measure-byte = { $value ->
    [one] { $number } byte
   *[other] { $number } bytes
}
dukui-measure-byte-long = { $value ->
    [one] { $number } byte
   *[other] { $number } bytes
}
dukui-measure-kilobyte = { $number } KB
dukui-measure-kilobyte-long = { $value ->
    [one] { $number } kilobyte
   *[other] { $number } kilobytes
}
dukui-measure-megabyte = { $number } MB
dukui-measure-megabyte-long = { $value ->
    [one] { $number } megabyte
   *[other] { $number } megabytes
}
dukui-measure-gigabyte = { $number } GB
dukui-measure-gigabyte-long = { $value ->
    [one] { $number } gigabyte
   *[other] { $number } gigabytes
}
dukui-measure-terabyte = { $number } TB
dukui-measure-terabyte-long = { $value ->
    [one] { $number } terabyte
   *[other] { $number } terabytes
}
dukui-measure-petabyte = { $number } PB
dukui-measure-petabyte-long = { $value ->
    [one] { $number } petabyte
   *[other] { $number } petabytes
}
dukui-measure-byte-per-second = { $number } B/s
dukui-measure-byte-per-second-long = { $value ->
    [one] { $number } byte per second
   *[other] { $number } bytes per second
}
dukui-measure-kilobyte-per-second = { $number } KB/s
dukui-measure-kilobyte-per-second-long = { $value ->
    [one] { $number } kilobyte per second
   *[other] { $number } kilobytes per second
}
dukui-measure-megabyte-per-second = { $number } MB/s
dukui-measure-megabyte-per-second-long = { $value ->
    [one] { $number } megabyte per second
   *[other] { $number } megabytes per second
}
dukui-measure-gigabyte-per-second = { $number } GB/s
dukui-measure-gigabyte-per-second-long = { $value ->
    [one] { $number } gigabyte per second
   *[other] { $number } gigabytes per second
}
dukui-measure-bit-per-second = { $number } bit/s
dukui-measure-bit-per-second-long = { $value ->
    [one] { $number } bit per second
   *[other] { $number } bits per second
}
dukui-measure-kilobit-per-second = { $number } kbit/s
dukui-measure-kilobit-per-second-long = { $value ->
    [one] { $number } kilobit per second
   *[other] { $number } kilobits per second
}
dukui-measure-megabit-per-second = { $number } Mbit/s
dukui-measure-megabit-per-second-long = { $value ->
    [one] { $number } megabit per second
   *[other] { $number } megabits per second
}
dukui-measure-gigabit-per-second = { $number } Gbit/s
dukui-measure-gigabit-per-second-long = { $value ->
    [one] { $number } gigabit per second
   *[other] { $number } gigabits per second
}
dukui-measure-millisecond = { $number } ms
dukui-measure-millisecond-long = { $value ->
    [one] { $number } millisecond
   *[other] { $number } milliseconds
}
dukui-measure-second = { $number } s
dukui-measure-second-long = { $value ->
    [one] { $number } second
   *[other] { $number } seconds
}
dukui-measure-minute = { $number } min
dukui-measure-minute-long = { $value ->
    [one] { $number } minute
   *[other] { $number } minutes
}
dukui-measure-hour = { $number } h
dukui-measure-hour-long = { $value ->
    [one] { $number } hour
   *[other] { $number } hours
}
dukui-measure-day = { $number } d
dukui-measure-day-long = { $value ->
    [one] { $number } day
   *[other] { $number } days
}
dukui-measure-week = { $number } wk
dukui-measure-week-long = { $value ->
    [one] { $number } week
   *[other] { $number } weeks
}
dukui-measure-degree = { $number }°
dukui-measure-degree-long = { $value ->
    [one] { $number } degree
   *[other] { $number } degrees
}
dukui-measure-radian = { $number } rad
dukui-measure-radian-long = { $value ->
    [one] { $number } radian
   *[other] { $number } radians
}
dukui-measure-revolution-per-minute = { $number } rpm
dukui-measure-revolution-per-minute-long = { $value ->
    [one] { $number } revolution per minute
   *[other] { $number } revolutions per minute
}
dukui-format-date-short = { DATETIME($when, dateStyle: "short", timeZone: "UTC") }
dukui-format-date-digits = { DATETIME($when, year: "numeric", month: "numeric", day: "numeric", timeZone: "UTC") }
dukui-format-date-medium = { DATETIME($when, dateStyle: "medium", timeZone: "UTC") }
dukui-format-date-long = { DATETIME($when, dateStyle: "long", timeZone: "UTC") }
dukui-format-date-full = { DATETIME($when, dateStyle: "full", timeZone: "UTC") }
dukui-format-time = { DATETIME($when, timeStyle: "short", timeZone: "UTC") }
dukui-format-time-seconds = { DATETIME($when, timeStyle: "medium", timeZone: "UTC") }
dukui-format-weekday-narrow = { DATETIME($when, weekday: "narrow", timeZone: "UTC") }
dukui-format-weekday-short = { DATETIME($when, weekday: "short", timeZone: "UTC") }
dukui-format-weekday-long = { DATETIME($when, weekday: "long", timeZone: "UTC") }
dukui-format-month = { DATETIME($when, month: "long", timeZone: "UTC") }
dukui-format-month-year = { DATETIME($when, year: "numeric", month: "long", timeZone: "UTC") }
dukui-format-month-day = { DATETIME($when, month: "short", day: "numeric", timeZone: "UTC") }
dukui-format-month-day-long = { DATETIME($when, month: "long", day: "numeric", timeZone: "UTC") }
dukui-format-month-day-full = { DATETIME($when, weekday: "long", month: "long", day: "numeric", timeZone: "UTC") }
dukui-format-list = { LIST($items) }

# How long ago or from now an instant is (section 14.3).
dukui-format-relative-now = now
dukui-format-relative-minutes-ago = { $count ->
    [one] { $count } minute ago
   *[other] { $count } minutes ago
}
dukui-format-relative-minutes-in = { $count ->
    [one] in { $count } minute
   *[other] in { $count } minutes
}
dukui-format-relative-hours-ago = { $count ->
    [one] { $count } hour ago
   *[other] { $count } hours ago
}
dukui-format-relative-hours-in = { $count ->
    [one] in { $count } hour
   *[other] in { $count } hours
}
dukui-format-relative-days-ago = { $count ->
    [one] { $count } day ago
   *[other] { $count } days ago
}
dukui-format-relative-days-in = { $count ->
    [one] in { $count } day
   *[other] in { $count } days
}
dukui-format-relative-weeks-ago = { $count ->
    [one] { $count } week ago
   *[other] { $count } weeks ago
}
dukui-format-relative-weeks-in = { $count ->
    [one] in { $count } week
   *[other] in { $count } weeks
}
dukui-format-relative-months-ago = { $count ->
    [one] { $count } month ago
   *[other] { $count } months ago
}
dukui-format-relative-months-in = { $count ->
    [one] in { $count } month
   *[other] in { $count } months
}
dukui-format-relative-years-ago = { $count ->
    [one] { $count } year ago
   *[other] { $count } years ago
}
dukui-format-relative-years-in = { $count ->
    [one] in { $count } year
   *[other] in { $count } years
}

# Number fields (section 14.6).
dukui-number-not-a-number = Enter a number.
# A bound shows every digit it has, not the three NUMBER keeps by default.
dukui-number-range = Enter a number from { NUMBER($min, maximumFractionDigits: 20) } to { NUMBER($max, maximumFractionDigits: 20) }.
dukui-number-percent-range = Enter a percentage from { NUMBER($min, style: "percent", maximumFractionDigits: 18) } to { NUMBER($max, style: "percent", maximumFractionDigits: 18) }.

# Saving a document in an encoding that cannot spell all of its text (section 14.6).
dukui-document-unencodable = { $encoding } cannot spell the character { $character } on line { $line }.

# Choices and the combo box's list (section 12).
dukui-choice-none = No choices
dukui-choice-count = { $count ->
    [one] { $count } choice
   *[other] { $count } choices
}

# The list of suggestions under a search field, a combo field or a token
# field (section 12).
dukui-suggestions-count = { $count ->
    [one] { $count } suggestion
   *[other] { $count } suggestions
}

# What the screen reader hears of a calendar's day besides its date
# (section 12).
dukui-calendar-today = Today
dukui-calendar-marked = Has entries
# The name of a week's row of days for the screen reader; $day is its first.
dukui-week-of = Week of { $day }

# The token field (section 12).
dukui-token-added = Added { $name }
dukui-tokens-added = { $count ->
    [one] Added { $count } item
   *[other] Added { $count } items
}
dukui-token-already = { $name } is already in the field
dukui-token-removed = Removed { $name }
dukui-token-most = This field holds at most { $count } items.

# The emoji and symbols picker (section 14.6).
dukui-emoji-title = Emoji & Symbols
dukui-emoji-search = Search emoji and symbols
dukui-emoji-placeholder = Search by name
dukui-emoji-results = Emoji and symbols
dukui-emoji-none = No emoji or symbol matches.
dukui-emoji-recent = Recent
dukui-emoji-tones = Skin tone
dukui-emoji-toned = { $name }: { $tone }
dukui-emoji-tone-plain = default skin tone
dukui-emoji-tone-light = light skin tone
dukui-emoji-tone-medium-light = medium-light skin tone
dukui-emoji-tone-medium = medium skin tone
dukui-emoji-tone-medium-dark = medium-dark skin tone
dukui-emoji-tone-dark = dark skin tone
dukui-emoji-group-smileys = Smileys & Emotion
dukui-emoji-group-people = People & Body
dukui-emoji-group-animals = Animals & Nature
dukui-emoji-group-food = Food & Drink
dukui-emoji-group-travel = Travel & Places
dukui-emoji-group-activities = Activities
dukui-emoji-group-objects = Objects
dukui-emoji-group-symbols = Symbols
dukui-emoji-group-flags = Flags
dukui-emoji-group-arrows = Arrows
dukui-emoji-group-math = Math
dukui-emoji-group-currency = Currency
dukui-emoji-group-punctuation = Punctuation
dukui-emoji-group-letters = Letters with Marks

# The steps a text control's edits make, which Undo and Redo name by
# the kind of edit that began them (section 9.10).
dukui-undo-edit-typing = Typing
dukui-undo-edit-delete = Delete
dukui-undo-edit-paste = Paste
dukui-undo-edit-cut = Cut
dukui-undo-edit-drop = Drop
dukui-undo-edit-formatting = Formatting
dukui-undo-edit-replace = Replace
dukui-undo-edit-completion = Completion
dukui-undo-edit-check = Check
dukui-undo-edit-input = Input

# The text fields (section 10.2): what a field says when it holds back
# what a person did, and why a command on its text is unavailable.
dukui-field-length-limit =
    { $count ->
        [one] No more than { NUMBER($count) } character
       *[other] No more than { NUMBER($count) } characters
    }
dukui-field-paste-cut = Only the first part was pasted
dukui-field-copied = Copied
dukui-field-nothing-selected = Nothing is selected.
dukui-field-secret-not-copied = A password is never copied.
dukui-field-read-only = This text is read-only.
dukui-field-caps-lock = Caps Lock is on.

# What a code editor says: of what a checker found, before its own words,
# and of the place the cursor is at.
dukui-editor-mistake = Mistake: { $message }
dukui-editor-warning = Warning: { $message }
dukui-editor-note = Note: { $message }
dukui-editor-mistake-sign = Mistake
dukui-editor-warning-sign = Warning
dukui-editor-note-sign = Note
dukui-editor-no-problems = No problem is marked in this text.
dukui-editor-nothing-here = There is nothing to say about this place.
dukui-editor-no-comments = This kind of text has no comments.
dukui-editor-sign = Line { $line }: { $words }
dukui-editor-fold-marker = What is under line { $line }
dukui-editor-folded = { $lines ->
    [one] One line is folded away.
   *[other] { $lines } lines are folded away.
}
dukui-editor-folded-all = { $parts ->
    [0] There is nothing to fold.
    [one] One part is folded.
   *[other] { $parts } parts are folded.
}
dukui-editor-unfolded = Unfolded.
dukui-editor-unfolded-all = Everything is unfolded.
dukui-editor-nothing-to-fold = Nothing here can be folded.
dukui-editor-nothing-to-unfold = Nothing here is folded.

# The characters of code that do not show, by the name on the card at their
# mark: "Zero-width space, U+200B".
dukui-hidden-named = { $name }, { $code }
dukui-hidden-control = Control character
dukui-hidden-no-break-space = No-break space
dukui-hidden-narrow-no-break-space = Narrow no-break space
dukui-hidden-other-space = Space of another width
dukui-hidden-soft-hyphen = Soft hyphen
dukui-hidden-zero-width-space = Zero-width space
dukui-hidden-zero-width-non-joiner = Zero-width non-joiner
dukui-hidden-zero-width-joiner = Zero-width joiner
dukui-hidden-word-joiner = Word joiner
dukui-hidden-byte-order-mark = Byte order mark
dukui-hidden-left-to-right-mark = Left-to-right mark
dukui-hidden-right-to-left-mark = Right-to-left mark
dukui-hidden-turns-order = Sign that turns the order of the letters around
dukui-hidden-filler = Letter that shows nothing
dukui-hidden-invisible = Invisible character

# The find bar of a code editor (section 14.9), and of a view of two versions
# of a text. The names of its parts are on its buttons where they have room,
# and are what the screen reader says.
dukui-find-words = Find
dukui-find-case = Match case
dukui-find-whole = Whole words
dukui-find-pattern = Pattern
dukui-find-within = In the selection
dukui-find-changes = In changes only
dukui-find-previous = Previous match
dukui-find-next = Next match
dukui-find-close = Close
dukui-find-with = Replace with
dukui-find-replace = Replace
dukui-find-replace-all = { $count ->
    [0] Replace all
   *[other] Replace all { $count }
}
# Which match the cursor is at, and how many there are. "More than" is said
# once there are more than are kept.
dukui-find-place = { $place } of { $count }
dukui-find-place-of-more = { $place } of more than { $count }
dukui-find-count = { $count } found
dukui-find-more = More than { $count } found
dukui-find-so-far = { $count } so far
dukui-find-none = Nothing found
dukui-find-looking = Still looking
# Said under the count when a pattern began a match that did not end within
# the length that is looked through.
dukui-find-missed = Matches longer than 16 MB are left out.
dukui-find-replaced = { $count ->
    [one] Replaced one match.
   *[other] Replaced { $count } matches.
}
# The bar that goes to a line: "Line [12:5] of 13 [Go]".
dukui-find-line = Line
dukui-find-of-lines = of { $count }
dukui-find-go = Go
dukui-find-no-line = Type the number of a line, as 12, or of a line and a letter in it, as 12:5.
dukui-find-at-line = Line { $line }
# What is not right with a pattern, and at which letter of it.
dukui-find-never-closed = { NUMBER($letter, type: "ordinal") ->
    [one] This bracket is never closed, at the { $letter }st letter.
    [two] This bracket is never closed, at the { $letter }nd letter.
    [few] This bracket is never closed, at the { $letter }rd letter.
   *[other] This bracket is never closed, at the { $letter }th letter.
}
dukui-find-never-opened = { NUMBER($letter, type: "ordinal") ->
    [one] This bracket was never opened, at the { $letter }st letter.
    [two] This bracket was never opened, at the { $letter }nd letter.
    [few] This bracket was never opened, at the { $letter }rd letter.
   *[other] This bracket was never opened, at the { $letter }th letter.
}
dukui-find-nothing-to-repeat = { NUMBER($letter, type: "ordinal") ->
    [one] There is nothing before this to repeat, at the { $letter }st letter.
    [two] There is nothing before this to repeat, at the { $letter }nd letter.
    [few] There is nothing before this to repeat, at the { $letter }rd letter.
   *[other] There is nothing before this to repeat, at the { $letter }th letter.
}
dukui-find-wrong-count = { NUMBER($letter, type: "ordinal") ->
    [one] This count of how often is not right, at the { $letter }st letter.
    [two] This count of how often is not right, at the { $letter }nd letter.
    [few] This count of how often is not right, at the { $letter }rd letter.
   *[other] This count of how often is not right, at the { $letter }th letter.
}
dukui-find-nothing-after-backslash = { NUMBER($letter, type: "ordinal") ->
    [one] Nothing comes after this backslash, at the { $letter }st letter.
    [two] Nothing comes after this backslash, at the { $letter }nd letter.
    [few] Nothing comes after this backslash, at the { $letter }rd letter.
   *[other] Nothing comes after this backslash, at the { $letter }th letter.
}
dukui-find-backslash-unknown = { NUMBER($letter, type: "ordinal") ->
    [one] A backslash means nothing before this letter, at the { $letter }st letter.
    [two] A backslash means nothing before this letter, at the { $letter }nd letter.
    [few] A backslash means nothing before this letter, at the { $letter }rd letter.
   *[other] A backslash means nothing before this letter, at the { $letter }th letter.
}
dukui-find-wrong-range = { NUMBER($letter, type: "ordinal") ->
    [one] This range runs backward, at the { $letter }st letter.
    [two] This range runs backward, at the { $letter }nd letter.
    [few] This range runs backward, at the { $letter }rd letter.
   *[other] This range runs backward, at the { $letter }th letter.
}
dukui-find-no-looking-back = { NUMBER($letter, type: "ordinal") ->
    [one] A pattern cannot look back or ahead, at the { $letter }st letter.
    [two] A pattern cannot look back or ahead, at the { $letter }nd letter.
    [few] A pattern cannot look back or ahead, at the { $letter }rd letter.
   *[other] A pattern cannot look back or ahead, at the { $letter }th letter.
}
dukui-find-wrong-here = { NUMBER($letter, type: "ordinal") ->
    [one] This pattern is not right, at the { $letter }st letter.
    [two] This pattern is not right, at the { $letter }nd letter.
    [few] This pattern is not right, at the { $letter }rd letter.
   *[other] This pattern is not right, at the { $letter }th letter.
}
dukui-find-too-large = This pattern is too large.
# A count at the end of a row (section 13.1): "Inbox, 3 unread".

dukui-badge-count = { $count }
dukui-badge-unread = { $count } unread

# Lists (section 13.1): a section's header tells the screen reader how many
# items the section holds.

dukui-list-section-items =
    { $count ->
        [one] 1 item
       *[other] { $count } items
    }

# A row whose item is gone while the rows hold still (section 13.1): the row
# stays, faint, and the screen reader says this after its name.

dukui-list-row-ended = No longer there

# What the screen reader says after the name of a row whose tick box is
# empty; a ticked one it says is checked.

dukui-tick-off = Not checked

# What the screen reader offers to do with the tick box of a row that opens
# when it is pressed.

dukui-tick-row = Check
dukui-untick-row = Uncheck

# What the screen reader says a press does on a chip with a cross: one
# thing a search is narrowed to, which a press takes away.

dukui-chip-remove = Remove

# In the row of a step of a history that the person took back, before the
# button that does it again.

dukui-step-undone = Undone

# Two pictures compared, as a file before and after a change.

dukui-compare-before = Before
dukui-compare-after = After
dukui-compare-line = Line between before and after
dukui-compare-differs = { $percent } differs
# $percent is 1 percent, as the person writes it.
dukui-compare-little = Less than { $percent } differs
dukui-compare-same = Nothing differs
dukui-compare-working = Comparing…
# $most is how many millions of pixels are compared at most: 64.
dukui-compare-too-large = Too large to compare: over { $most } megapixels
dukui-compare-sizes =
    Before { $before-width } × { $before-height } pixels, after { $after-width } × { $after-height } pixels

# In the row of a list that is read a part at a time, where the part could
# not be read, before a button that tries it again.
dukui-list-row-unread = Could not be read
dukui-list-row-try-again = Try Again

# Tables (section 13.2): a column's header tells the screen reader how the
# table is sorted by it, and its place when it is sorted by several keys.

dukui-table-sorted =
    { $direction ->
        [descending] Sorted descending
       *[ascending] Sorted ascending
    }{ $keys ->
        [one] {""}
       *[other] , key { $place } of { $keys }
    }

# The menu of a table's columns, which a header opens: after the columns,
# the ones shown under More, and what fits the columns to what they hold.

dukui-table-more-columns = More
dukui-table-fit-column = Fit this one
dukui-table-fit-columns = Fit all
dukui-table-reset-columns = Put the columns back
dukui-table-column-always-shows = This column always shows.
dukui-table-columns-are-so = The columns are already like that.

# Trees (section 13.3): the row under an expanded item whose children are
# not loaded yet, which the screen reader reads, and the one under an
# expanded item with no children.

dukui-tree-loading = Loading
dukui-tree-empty = Empty

# A list's scroll bar marks (section 11.6): the reader's menu of the scroll
# bar counts the marks by kind.

dukui-list-marks-menu = Marks on the scroll bar
dukui-list-marks-errors =
    { $count ->
        [one] 1 error
       *[other] { $count } errors
    }
dukui-list-marks-warnings =
    { $count ->
        [one] 1 warning
       *[other] { $count } warnings
    }
dukui-list-marks-changes =
    { $count ->
        [one] 1 change
       *[other] { $count } changes
    }
dukui-list-marks-matches =
    { $count ->
        [one] 1 match
       *[other] { $count } matches
    }

# A list's index of its sections (section 13.1): the reader hears the
# sections as a list of links.

dukui-list-index = Sections

# Dialogs and the undo bar (sections 20.3 and 17.4): DukUI's own Cancel,
# the task dialog's details, and the bar at a window's foot.

dukui-dialog-cancel = Cancel
# The question a press asks that stands for holding a button down: "Erase
# everything?".
dukui-confirm-question = { $label }?
dukui-dialog-show-details = Show details
dukui-dialog-hide-details = Hide details
dukui-bar-undo = Undo
dukui-bar-close = Dismiss
dukui-bar-lead-and-rest = { $lead } { $rest }

# What DukUI tells the person of the app itself (section 21.1), in a bar at
# a window's foot: that writing its files fails, and that a damaged file was
# renamed.

dukui-notice-not-saved = Your changes are not being saved. { $reason }
dukui-notice-try-again = Try Again
dukui-notice-set-aside = A settings file was damaged, so its settings are back to the defaults. The damaged file was kept as { $file }.
dukui-notice-set-aside-yesterday = A file of this app was damaged, so what it holds is as it was yesterday or the last time before. The damaged file was kept as { $file }.
dukui-notice-seen = OK
dukui-notice-not-restored = Your windows from last time were not opened, because the app quit while it was opening them.
dukui-notice-restore = Restore Windows

## Links

# { $site } is the host of a web address, such as "example.org".
dukui-link-no-app = No app on this computer opens links to { $site }.
dukui-link-no-settings = Settings cannot be opened from an app yet.
dukui-help-none = There is no help page for this window yet.
dukui-link-no-manual = The manual cannot be opened from an app yet.
dukui-link-no-tool = The system’s tools cannot be opened from an app yet.
# { $page } is what was asked for, such as "useradd" where "useradd(8)" is one.
dukui-link-no-page = The manual has no page “{ $page }”.

# { $name } is the name of a file or a folder, and { $reason } a sentence.
dukui-show-in-folder-failed = “{ $name }” cannot be shown in its folder. { $reason }
dukui-notice-not-now = Not Now
dukui-notice-updated = { $app } was updated. Restart to use the new version.
dukui-notice-restart = Restart
dukui-notice-close = Close
dukui-quit-saving = { $app } is saving { $what }.
dukui-quit-settings = its settings
dukui-quit-keep-waiting = Keep Waiting
dukui-quit-stop = Stop

## Notifications

# The last line of a notification that something other than the person
# asked for: { $client } is a client's name, and { $site } the host of a
# web address.
dukui-notification-client = At { $client }'s client's request
dukui-notification-page = At { $site }'s request
# The words in a notification's empty reply field, unless the app names its
# own.
dukui-notification-reply = Reply

## Signing in

dukui-sign-in-canceled = Signing in was canceled.
dukui-sign-in-busy = Another sign-in is open.
dukui-sign-in-no-window = The window to sign in could not be opened.

# Menus (section 20.1): the standard menus' titles, the Find submenu, and
# the reason of a standard item that nothing in the window handles.

dukui-menu-file = File
    .access-key = F
dukui-menu-edit = Edit
    .access-key = E
dukui-menu-view = View
    .access-key = V
dukui-menu-format = Format
    .access-key = o
dukui-menu-window = Window
    .access-key = W
dukui-menu-help = Help
    .access-key = H
dukui-menu-find = Find
dukui-menu-unhandled = Nothing here handles this now.
dukui-menu-show-details = Show Details

# Command bars (sections 12 and 20.1): the button that holds the entries
# that do not fit, and the dialog that arranges a bar.

dukui-bar-more = More
dukui-bar-customize = Customize Toolbar
dukui-bar-customize-shown = In the toolbar
dukui-bar-customize-available = Available
dukui-bar-customize-reset = Reset
dukui-bar-customize-done = Done
dukui-bar-customize-unavailable = Nothing to change here.
dukui-bar-customize-add = Add
dukui-bar-customize-add-entry = Add { $entry }
dukui-bar-customize-remove = Remove
dukui-bar-customize-remove-entry = Remove { $entry }
dukui-bar-customize-up = Up
dukui-bar-customize-up-entry = Move { $entry } up
dukui-bar-customize-down = Down
dukui-bar-customize-down-entry = Move { $entry } down

# Breadcrumbs (section 12): the name of the region the screen reader moves
# to, and of the button that holds the folded part of a path.

# What the reader says after the name of a page in a list whose pages are
# in groups, as the one of Settings: "Taskbar, page 3 of 5 in Personalize".
dukui-nav-page = page { $place } of { $count } in { $group }

dukui-breadcrumb = Path
dukui-breadcrumb-folded = Earlier places

# Page stacks and splits (sections 11.5, 11.7 and 11.9): the Back button that
# names the page below, why Back or Forward cannot run at a stack's ends, a
# split's handle, and the page of a pane without a title in a compact room.

dukui-pages-back-to = Back to { $page }
dukui-pages-first = This is the first page.
dukui-pages-last = There is no page to go forward to.

# The steps of a flow.
dukui-steps-place = Step { $step } of { $count }: { $title }
dukui-steps-number = { $step }
dukui-split-resize = Resize panes
dukui-split-pane = Pane { $number }
dukui-column-resize = Resize the { $column } column
dukui-column-resize-numbered = Resize column { $number }

# Meters (section 12): what the screen reader says after a meter's value
# outside the middle of its range, and what its color means.

dukui-meter-low = { $value }, low
dukui-meter-high = { $value }, high
dukui-meter-good = Good
dukui-meter-fair = Could be better
dukui-meter-poor = Needs attention
# A bar that runs out (`meter(..).runs_out(..)`).
dukui-meter-seconds-left =
    { $seconds ->
        [one] 1 second left
       *[other] { $seconds } seconds left
    }

# Avatars (section 12): where a person is, which the screen reader says
# after their name.

dukui-presence-online = Online
dukui-presence-away = Away
dukui-presence-busy = Busy
dukui-presence-offline = Offline

# What the screen reader finds in place of content that is loading
# (`.placeholder_while`, section 12).

dukui-loading = Loading

# Pictures (section 22.5): why one is not shown, and what an animated one says.
dukui-image-missing = The picture was not found.
dukui-image-unreadable = The picture's file could not be read.
dukui-image-invalid = The picture's size or pixels are not valid.
dukui-image-unknown = The file is not a picture in a format this system reads.
dukui-image-extra-codecs = The picture's format needs the extra codecs, which are not installed.
dukui-image-damaged = The picture's file is damaged.
dukui-image-too-large = The picture is larger than pictures may be.
dukui-image-address = The picture's address is not one that is fetched.
dukui-image-local = The picture's address leads to this computer or the network around it.
dukui-image-permission = This app may not use the network.
dukui-image-unreachable = The picture could not be fetched from the web.
dukui-image-retry = Try Again
dukui-image-play = Play
dukui-image-pause = Pause
dukui-image-playing = Playing
dukui-image-paused = Paused

# Files (section 20.6): why a file call failed.
dukui-file-not-found = The file was not found.
dukui-file-denied = You are not allowed to do that with this file.
dukui-file-exists = Something with that name is already there.
dukui-file-full = The disk is full.
dukui-file-gone = The drive or network folder with the file is no longer there.
dukui-file-too-large = The file is too large.
dukui-file-damaged = The disk could not read the file.
dukui-file-newer = A newer version of the app wrote the file, so this one leaves it as it is.
dukui-file-failed = The file could not be used.
dukui-file-busy = Another one was asked for just before. Wait a moment, and try again.

# Why an app does not work in a folder that the person chose for it, as it asks
# for the folder again. What is needed is something that the person can do.

dukui-in-place-home = Your whole home folder holds your keys and settings. Choose a folder inside it.
dukui-in-place-keys = This folder holds keys, or files that programs start from. Choose another, or one in it that has none.
dukui-in-place-system = This folder belongs to the system or to another app. Choose a folder of your own.
dukui-in-place-link = A link is in its place. Choose the folder it leads to.
dukui-in-place-drive = This folder is on a drive that can be unplugged, or on another computer. Copy it to this computer first.
dukui-in-place-hidden = This folder, or one that it is in, has characters in its name that cannot be seen. Rename that one first.
dukui-in-place-other-name = A file in this folder is also one of your keys or settings, under a second name. Choose another folder.
dukui-in-place-too-large = This folder holds too many files to look through. Choose a folder inside it.
dukui-in-place-to-read = The app may only read this folder. Let it change the folder in Settings first.
dukui-in-place-around = The app has a folder inside this one already. Choose a folder beside it, or that one.
dukui-in-place-moved = The folder is not there anymore, or you took it back. Choose it again.
dukui-in-place-too-many = The app works in as many folders as it can have. Take one back in Settings first.
dukui-in-place-at-terminal = The app was started at a terminal. Start it from the desktop to work in a folder.
dukui-in-place-failed = The app could not be given this folder. Try it again.

# Git's settings, which an app reads with the person's permission: why it got
# none.
dukui-git-settings-denied = You do not let this app read your name and email from Git’s settings.
dukui-git-settings-unreadable = Git’s settings cannot be read.
dukui-git-settings-unavailable = This system cannot read Git’s settings for an app.

# Files that an administrator saves (section 20.6): why one was not, and why
# the program that reads a file did not check a text.
dukui-save-changed = Another program changed the file, so it was not saved.
dukui-save-canceled = The file was not saved.
dukui-save-not-administrator = Only an administrator can change this file.
dukui-save-not-allowed = The app cannot change this file.
dukui-save-busy = The system is asking about another file, or was told no too often. Try again later.
dukui-save-not-kept = The file was not saved, because the new one could not have the same owner and permissions.
dukui-save-failed = The file could not be saved.
dukui-save-never-system = This file is part of the system, and only an update changes it.
dukui-save-never-app = This file is part of an app, and only an update changes it.
dukui-save-never-link = This is a link to { $path }. Open that file to change it.
dukui-save-never-names = This file has more than one name, so it cannot be saved here.
dukui-save-never-special = This is not a file with text.
dukui-save-never-too-large = The file is too large to be saved as an administrator.
dukui-check-busy = The system is checking another file. Try again in a moment.
dukui-check-failed = The text could not be checked.

# An administrator's work (section 4.3 of the design of the tools): why it was
# not done.
dukui-administrator-canceled = Nothing was changed.
dukui-administrator-not-now = The system could not ask you just now. Try again.
dukui-administrator-person-only = An AI client cannot change this. Change it here yourself.
dukui-administrator-none = Only an administrator can change this.
dukui-administrator-not-allowed = This app cannot change this.
dukui-administrator-gone = The system did not answer, so this may not have changed.
dukui-administrator-failed = This was not changed: { $why }
dukui-administrator-partly = Only a part of this was changed: { $why }

# What the reader says of a drag (section 16.4).
dukui-drag-started = { $count ->
    [one] Dragging { $count } item
   *[other] Dragging { $count } items
}
dukui-drag-copied = { $count ->
    [one] Copied { $count } item to { $target }
   *[other] Copied { $count } items to { $target }
}
dukui-drag-moved = { $count ->
    [one] Moved { $count } item to { $target }
   *[other] Moved { $count } items to { $target }
}
dukui-drag-linked = { $count ->
    [one] Linked { $count } item in { $target }
   *[other] Linked { $count } items in { $target }
}
dukui-drag-copied-nameless = { $count ->
    [one] Copied { $count } item
   *[other] Copied { $count } items
}
dukui-drag-moved-nameless = { $count ->
    [one] Moved { $count } item
   *[other] Moved { $count } items
}
dukui-drag-linked-nameless = { $count ->
    [one] Linked { $count } item
   *[other] Linked { $count } items
}
dukui-drag-canceled = Drag canceled
dukui-drag-failed = The dropped items could not be made: { $reason }
dukui-drag-not-made = The dropped items could not be made.
dukui-drag-gone = The place the items were dropped on closed before they arrived.

# After what a drop does, while a drag is over its place, as in "Move to
# Receipts  Ctrl to copy": the key that has the drop do the other thing.
dukui-drag-key-copies = { $key } to copy
dukui-drag-key-moves = { $key } to move

# The About window (section 9.6).
dukui-about-title = About { $name }
dukui-about-version = Version { $says }
dukui-about-publisher = Published by { $says }
dukui-about-license = License: { $says }
dukui-about-website = Website: { $says }
dukui-about-support = Support: { $says }
dukui-about-system = This app is part of Dukovo.
dukui-about-licenses = Licenses
dukui-about-components = Components
dukui-about-loading = Loading…
dukui-about-none = This app lists no components.
dukui-about-unread = The licenses could not be read: { $reason }
dukui-about-no-text = The app came with no text for this component.

# The sheet of Print (section 20.8).
dukui-print-title = Save as PDF
dukui-print-save = Save…
dukui-print-stop = Stop
dukui-print-untitled = Document
dukui-print-strip = Pages
dukui-print-counting = Counting…
dukui-print-page = Page { $page }
dukui-print-page-of = Page { $page } of { $all }
dukui-print-sheet-of = Sheet { $page } of { $all }
dukui-print-pages =
    { $count ->
        [one] 1 page
       *[other] { $count } pages
    }
dukui-print-sheets =
    { $count ->
        [one] 1 sheet
       *[other] { $count } sheets
    }
dukui-print-back = Previous page
dukui-print-forward = Next page
dukui-print-zoom-in = Larger
dukui-print-zoom-out = Smaller
dukui-print-at-first = This is the first page.
dukui-print-at-last = This is the last page.
dukui-print-at-largest = The page is as large as it gets.
dukui-print-at-smallest = The page is as small as it gets.
# The choices beside the page, each with what there is to choose from.
dukui-print-printer = Printer
dukui-print-which = Pages
dukui-print-which-every = All
dukui-print-which-all =
    { $count ->
        [one] The one page
       *[other] All { $count }
    }
dukui-print-which-one = Page { $page }
dukui-print-which-some = Some of them
dukui-print-which-typed = Which
dukui-print-which-example = 1-3, 5
dukui-print-which-unread = Write the pages as in 1-3, 5.
dukui-print-paper = Paper
dukui-print-paper-letter = Letter, { $width } × { $height } in
dukui-print-paper-legal = Legal, { $width } × { $height } in
dukui-print-paper-tabloid = Tabloid, { $width } × { $height } in
dukui-print-paper-a3 = A3, { $width } × { $height } cm
dukui-print-paper-a4 = A4, { $width } × { $height } cm
dukui-print-paper-a5 = A5, { $width } × { $height } cm
dukui-print-turned = Turned
dukui-print-upright = Upright
dukui-print-wide = Wide
dukui-print-margins = Margins
dukui-print-margins-usual = As usual, { $length }
dukui-print-margins-narrow = Narrow, { $length }
dukui-print-margins-wide = Wide, { $length }
dukui-print-margins-none = None
dukui-print-inch = { $length } in
dukui-print-centimeter = { $length } cm
dukui-print-scale = Size
dukui-print-fit = Fit the page
dukui-print-on-a-sheet = On a sheet
dukui-print-color = Color
dukui-print-in-color = In color
dukui-print-in-gray = In gray
dukui-print-numbers = Page numbers
dukui-print-more = More choices
# What the sheet says of the file.
dukui-print-words = The words stay words: it can be searched and read aloud.
dukui-print-words-and-size = The words stay words: it can be searched and read aloud. About { $size }.
dukui-print-smaller = It is wider than the paper, so it is printed at { $size } of its size.
dukui-print-nothing = There is nothing to print.
dukui-print-no-room-for-numbers = With no margins there is no room for page numbers.
dukui-print-past-end =
    { $pages ->
        [one] The document has { $pages } page.
       *[other] The document has { $pages } pages.
    }
dukui-print-saving = Writing page { $page } of { $all }
dukui-print-save-progress = Saving
dukui-print-stopping = Stopping. Stop once more closes this at once.
dukui-print-stopped = Stopped. Nothing was saved.
dukui-print-busy = The file is being written.
dukui-pdf-failed = The PDF could not be made.
dukui-pdf-picture = { $picture } could not be read, so no PDF was made.

# The file and folder choosers (section 20.6).
dukui-chooser-open-title = Open a file
dukui-chooser-open-many-title = Open files
dukui-chooser-save-title = Save as
dukui-chooser-folder-title = Choose a folder
dukui-chooser-open = Open
dukui-chooser-save = Save
dukui-chooser-choose = Choose
dukui-chooser-go = Go
dukui-chooser-create = Create
dukui-chooser-replace = Replace
dukui-chooser-up = Up
dukui-chooser-new-folder = New Folder
dukui-chooser-home = Home
dukui-chooser-places = Places
dukui-chooser-files = Files
dukui-chooser-kinds = File type
dukui-chooser-name = Name
dukui-chooser-size = Size
dukui-chooser-modified = Modified
dukui-chooser-file-name = File name:
dukui-chooser-folder-name = Folder name:
dukui-chooser-path = Folder:
dukui-chooser-loading = Loading
dukui-chooser-empty = This folder is empty.
dukui-chooser-no-type = No files of this type here.
dukui-chooser-choose-first = Choose a file first.
dukui-chooser-bad-name = A name cannot be empty, “.” or “..”, or hold “/”.
dukui-chooser-lost = What is saved here is gone once the app closes. Choose another folder.
dukui-chooser-exists = “{ $name }” is already here. Replace it?
dukui-chooser-cut = Only the first { $count } entries of this folder are listed.
dukui-chooser-all-kinds = All supported files
dukui-chooser-all-files = All files
dukui-chooser-kind-folder = Folder
dukui-chooser-kind-text = Text
dukui-chooser-kind-markdown = Markdown
dukui-chooser-kind-html = Web pages
dukui-chooser-kind-pdf = PDF documents
dukui-chooser-kind-csv = CSV
dukui-chooser-kind-json = JSON
dukui-chooser-kind-png = PNG pictures
dukui-chooser-kind-jpeg = JPEG pictures
dukui-chooser-kind-image = Pictures
dukui-chooser-kind-video = Videos
dukui-chooser-kind-audio = Audio
dukui-chooser-kind-captions = Captions

# An app shown as it was, for its developer (section 24.4).
dukui-past-title = { $title }: step { $step } of { $steps }
# The time is one of the person's day, given in UTC.
dukui-past-was = As it was at { DATETIME($when, timeStyle: "medium", timeZone: "UTC") }.
dukui-past-still = Nothing pressed here changes the app.

# The inspector (section 24.1), which app developers read.
dukui-inspector-title = Inspector
dukui-inspector-title-of = Inspector: { $window }
dukui-inspector-panels = Panel
dukui-inspector-window = Window
dukui-inspector-lines = Tree
dukui-inspector-facts = Details
dukui-inspector-no-facts = Choose a line to see its details.
dukui-inspector-wrong = Problem

dukui-inspector-elements = Elements
dukui-inspector-accessibility = Accessibility
dukui-inspector-commands = Commands
dukui-inspector-frames = Frames
dukui-inspector-state = State
dukui-inspector-memory = Memory
dukui-inspector-network = Network
dukui-inspector-switches = Switches

dukui-inspector-no-elements = The window has not shown a view yet.
dukui-inspector-no-accessibility = The window has nothing for a screen reader to read.
dukui-inspector-no-commands = No command has run yet.
dukui-inspector-no-frames = The window has drawn no frame.
dukui-inspector-no-state = The app holds nothing.
dukui-inspector-no-memory = DukUI keeps nothing for the app.
dukui-inspector-no-network = The app has asked to send nothing since the inspector opened.
dukui-inspector-no-switches = There is nothing to switch.

dukui-inspector-pick = Pick an Element
dukui-inspector-flash = Flash What Each Frame Draws
dukui-inspector-clear = Clear
dukui-inspector-trim-hidden = Free as When Hidden
dukui-inspector-trim-low = Free as When Memory Is Low
dukui-inspector-trim-critical = Free as When Memory Is Critical

# Amounts.
dukui-inspector-place = { $width } × { $height } at { $x }, { $y }
dukui-inspector-place-of = { $place } of { $count }
dukui-inspector-bytes = { $count } bytes
dukui-inspector-kib = { $count } KiB
dukui-inspector-mib = { $count } MiB
dukui-inspector-ms = { $time } ms

# Elements.
dukui-inspector-not-placed = Not in the layout
dukui-inspector-focused = Has the focus
dukui-inspector-under-pointer = Under the pointer

# Accessibility.
dukui-inspector-rules = { $count ->
    [0] Every element keeps the screen reader’s rules.
    [one] One element breaks a rule.
   *[other] { $count } elements break a rule.
}

dukui-inspector-announced = { $count ->
    [0] Nothing was announced since the inspector opened.
    [one] One announcement since the inspector opened.
   *[other] { $count } announcements since the inspector opened.
}
dukui-inspector-announced-often = Up to { $most } announcements came within a second, which is more than a screen reader can read.

# Commands, what each changed, and the views they built again.
dukui-inspector-column-time = Time
dukui-inspector-column-place = Where
dukui-inspector-column-command = Command
dukui-inspector-column-with = With
dukui-inspector-column-from = From
# The time is one of the person's day, given in UTC.
dukui-inspector-time = { DATETIME($when, timeStyle: "medium", timeZone: "UTC") }
dukui-inspector-view = a view
dukui-inspector-from-person = you
dukui-inspector-from-app = app
dukui-inspector-from-task = task
dukui-inspector-from-timer = timer
dukui-inspector-from-stream = subscription
dukui-inspector-from-frame = animation
dukui-inspector-from-system = system
dukui-inspector-changed = What this step changed
dukui-inspector-choose-step = Choose a step to see what it changed.
dukui-inspector-earlier = Ran before the inspector opened. What it changed was not watched.
dukui-inspector-drawn = { $components }, { $took }
dukui-inspector-none-drawn = Nothing
dukui-inspector-drawn-and-left = { $drawn }. { $left }
# $components: the first of them. $more: how many others there are.
dukui-inspector-left-alone = { $more ->
    [0] { $count ->
        [one] { $components } was left alone
       *[other] { $components } were left alone
    }
   *[other] { $components } and { $more } more were left alone
}

# What a field of a model was and is.
dukui-inspector-kept = { $value }, unchanged
dukui-inspector-became = { $was } became { $is }
dukui-inspector-nothing = nothing
dukui-inspector-count-became = { $was ->
    [one] 1 item
   *[other] { $was } items
} became { $is }
dukui-inspector-with = { $what }: { $which }
dukui-inspector-item-added = { $item } at place { $place }
dukui-inspector-item-removed = { $item } is gone from place { $place }
dukui-inspector-item-became = { $was } at place { $place } became { $item }
dukui-inspector-key-added = { $key } is new
dukui-inspector-key-removed = { $key } is gone
dukui-inspector-key-changed = { $key } is another

# The line of time under the commands.
dukui-inspector-recording = Recording
dukui-inspector-not-recording = Not recording
dukui-inspector-not-recorded = The app does not record what it does, so there is no going back in time.
dukui-inspector-time-line = Line of time
dukui-inspector-step = Step { $step } of { $steps }
dukui-inspector-step-of = { $time }, { $command }
dukui-inspector-step-says = Step { $step } of { $steps }, { $time }, { $command }
dukui-inspector-no-steps = No step yet
dukui-inspector-no-such-step = There is no such step.
dukui-inspector-cannot-go = This app cannot be shown as it was.
dukui-inspector-is-now = The app is shown as it is now.
dukui-inspector-back = Step Back
dukui-inspector-forward = Step Forward
dukui-inspector-go-here = Go Here
dukui-inspector-now = Back to Now
dukui-inspector-copy = Copy the Command
dukui-inspector-make-test = Make a Test of This
dukui-inspector-save = Save…
dukui-inspector-save-failed = The recording was not saved: { $why }.
dukui-inspector-test-title = Save the Recording the Test Plays
dukui-inspector-test-asked = dukovo writes the test, and says in its terminal where.
dukui-inspector-test-copied = The test’s code is on the clipboard.
dukui-inspector-legend-person = you
dukui-inspector-legend-outside = tasks and timers
dukui-inspector-legend-app = the app itself
dukui-inspector-recorded-private = Recorded on this computer only. Secrets are left out.
dukui-inspector-recorded-full = The recording is full. What came after this is not in it.
dukui-inspector-beside-ended = The app could not be shown as it was: it ended first. The terminal says why.
dukui-inspector-beside-not-started = The app could not be shown as it was: { $why }.
dukui-inspector-beside-stopped = The app is shown as it was after step { $step }: { $why }.
dukui-inspector-beside-differs = After step { $step }, the app went another way than it did before.
dukui-inspector-beside-too-long = The recording is too long for a test. Save it, and keep the part that matters.
dukui-inspector-first-built = Built for the first time
dukui-inspector-via-app = sent by the app
dukui-inspector-via-control = by a { $kind }
dukui-inspector-via-shortcut = by a shortcut
dukui-inspector-via-menu = by a menu
dukui-inspector-via-palette = by the command palette
dukui-inspector-via-reader = by a screen reader
dukui-inspector-via-drop = by a drop
dukui-inspector-via-window = by the window’s Close
dukui-inspector-via-start = at the start
dukui-inspector-via-timer = by a timer
dukui-inspector-via-system = by the system
dukui-inspector-via-frame = by an animation’s next frame
dukui-inspector-via-stream = by a subscription
dukui-inspector-via-task = by a task
dukui-inspector-via-change = by a change of { $model }
dukui-inspector-via-answer = as the answer to { $command }
dukui-inspector-via-sent = sent by { $command }
dukui-inspector-via-undo = by an undo
dukui-inspector-via-redo = by a redo
dukui-inspector-by-person = The person
dukui-inspector-by-app = The app
dukui-inspector-by-client = The client { $name }
dukui-inspector-by-page = The page { $url }
dukui-inspector-because-here = Rebuilt because { $command } ran in it
dukui-inspector-because-inside = Rebuilt because { $command } ran in { $component } inside it
dukui-inspector-because-around = Rebuilt because { $command } ran in { $component } around it
dukui-inspector-because-model = Rebuilt because { $command } changed { $model }, which it reads
dukui-inspector-because-look = Rebuilt because the look or the languages changed
dukui-inspector-because-time = Rebuilt because the time or the time zone changed
dukui-inspector-because-clipboard = Rebuilt because the clipboard changed
dukui-inspector-because-power = Rebuilt because the power changed
dukui-inspector-because-network = Rebuilt because the network changed
dukui-inspector-because-permission = Rebuilt because a permission changed
dukui-inspector-because-terminal = Rebuilt because what there is of a Terminal changed
dukui-inspector-because-memory = Rebuilt because memory was given back
dukui-inspector-because-windows = Rebuilt because a window opened or closed
dukui-inspector-because-stored = Rebuilt because what the app stores changed
dukui-inspector-because-size-class = Rebuilt because the size class or the idiom changed
dukui-inspector-because-room = Rebuilt because it has other room
dukui-inspector-because-back = Rebuilt because it shows again

# Frames.
dukui-inspector-frame = Frame { $number }
dukui-inspector-frame-took = { $time } ms
dukui-inspector-frame-slow = { $time } ms, over the budget
dukui-inspector-frame-missed = { $time } ms, shown late
dukui-inspector-frame-discarded = { $time } ms, never shown
dukui-inspector-frames-took = A frame takes { $median } ms, and 99 in 100 at most { $p99 } ms, of a budget of { $budget } ms.
dukui-inspector-frames-answered = Input shows after { $median } ms, and 99 times in 100 within { $p99 } ms.
dukui-inspector-frames-missed = { $missed } of { $count } frames were shown late.
dukui-inspector-chart = The last { $count } frames: the slowest took { $slowest } ms, of a budget of { $budget } ms
dukui-inspector-chart-steps = Each bar, from the bottom: views, layout, drawing, the render thread. The line is the budget.

# State.
dukui-inspector-components = Components
dukui-inspector-models = Models
dukui-inspector-tasks = Tasks
dukui-inspector-pools = Thread pools
dukui-inspector-subscription = Subscription
dukui-inspector-reads = reads { $models }
dukui-inspector-read-by = { $count ->
    [0] read by no component
    [one] read by one component
   *[other] read by { $count } components
}
dukui-inspector-stored = Kept from run to run
dukui-inspector-task-waits = waits for a thread
dukui-inspector-task-runs = runs
dukui-inspector-task-at = { $percent }% { $said }
dukui-inspector-pool-cpu = CPU pool
dukui-inspector-pool-blocking = Blocking pool
dukui-inspector-pool-load = { $running } running, { $queued } waiting, { $threads } threads

# Memory.
dukui-inspector-memory-total = DukUI keeps { $size } that it can make again.
dukui-inspector-memory-hidden = Giving memory back as when hidden frees { $size }.
dukui-inspector-memory-low = Giving memory back as when memory is low frees { $size }.
dukui-inspector-memory-critical = Giving memory back as when memory is critical frees { $size }.
dukui-inspector-pictures = Pictures
dukui-inspector-text = Text layouts
dukui-inspector-glyphs = Glyphs
dukui-inspector-layers = Layers
dukui-inspector-buffers = Window buffers

# Network.
dukui-inspector-send-by = { $command }
dukui-inspector-send-refused = { $command }, refused

# Switches.
dukui-inspector-settings = Settings
dukui-inspector-features = Features
dukui-inspector-as-system = As the System
dukui-inspector-switch-scheme = Scheme
dukui-inspector-switch-window-color = Window color
dukui-inspector-switch-text-size = Text size
dukui-inspector-switch-direction = Direction
dukui-inspector-switch-languages = Test language
dukui-inspector-switch-motion = Reduce motion
dukui-inspector-switch-transparency = Reduce transparency
dukui-inspector-switch-size-class = Size class
dukui-inspector-switch-idiom = Used from
dukui-inspector-switch-saving = Power saving
dukui-inspector-switch-network = Network
dukui-inspector-switch-version = Built against DukUI
dukui-inspector-switch-display = Display
dukui-inspector-switch-feature = { $name }
dukui-inspector-no-window-color = The desktop mixes the window color, so an app cannot try another.
dukui-inspector-no-versions = No behavior has changed since the first DukUI.
dukui-inspector-no-display = Windows draw in standard color, so there is no wide-color or HDR display to try.
dukui-inspector-option-light = Light
dukui-inspector-option-dark = Dark
dukui-inspector-option-contrast = High contrast
dukui-inspector-option-percent = { $percent }%
dukui-inspector-option-left-to-right = Left to right
dukui-inspector-option-right-to-left = Right to left
dukui-inspector-option-on = On
dukui-inspector-option-off = Off
dukui-inspector-option-compact = Compact
dukui-inspector-option-regular = Regular
dukui-inspector-option-expanded = Expanded
dukui-inspector-option-desk = The desk
dukui-inspector-option-couch = The couch
dukui-inspector-option-online = Online
dukui-inspector-option-online-metered = Online, metered
dukui-inspector-option-online-constrained = Online, constrained
dukui-inspector-option-local = Local network only
dukui-inspector-option-portal = Behind a sign-in page
dukui-inspector-option-offline = Offline

# The names of the details.
dukui-inspector-fact-actions = Actions
dukui-inspector-fact-address = Address
dukui-inspector-fact-answered = From input to screen
dukui-inspector-fact-because = Why
dukui-inspector-fact-box = Box
dukui-inspector-fact-buffers = Buffers made
dukui-inspector-fact-by = Begun by
dukui-inspector-fact-command = Command
dukui-inspector-fact-commands = Commands
dukui-inspector-fact-component = Component
dukui-inspector-fact-content = Content box
dukui-inspector-fact-description = Description
dukui-inspector-fact-drawing-took = Drawing
dukui-inspector-fact-drawn = Drawn again
dukui-inspector-fact-earlier = Changed
dukui-inspector-fact-failed = Failed
dukui-inspector-fact-frees-critical = Freed when memory is critical
dukui-inspector-fact-frees-hidden = Freed when hidden
dukui-inspector-fact-frees-low = Freed when memory is low
dukui-inspector-fact-label = Label
dukui-inspector-fact-layers = Layers
dukui-inspector-fact-layout-took = Layout
dukui-inspector-fact-level = Level
dukui-inspector-fact-made = Made at
dukui-inspector-fact-model = Model
dukui-inspector-fact-name = Name
dukui-inspector-fact-owner = Owner
dukui-inspector-fact-pixels = Pixels drawn
dukui-inspector-fact-place = Place
dukui-inspector-fact-placeholder = Placeholder
dukui-inspector-fact-pool = Pool
dukui-inspector-fact-priority = Priority
dukui-inspector-fact-progress = Progress
dukui-inspector-fact-queued = Waiting
dukui-inspector-fact-ran-at = Ran at
dukui-inspector-fact-readers = Read by
dukui-inspector-fact-reads = Reads
dukui-inspector-fact-reason = Reason
dukui-inspector-fact-refused = Refused
dukui-inspector-fact-render-took = Render thread
dukui-inspector-fact-role = Role
dukui-inspector-fact-rule = Rule
dukui-inspector-fact-run-took = Run
dukui-inspector-fact-running = Running
dukui-inspector-fact-saved = Saved
dukui-inspector-fact-shortcut = Shortcut
dukui-inspector-fact-state = State
dukui-inspector-fact-subscription = Subscription
dukui-inspector-fact-threads-idle = Threads for idle work
dukui-inspector-fact-threads-normal = Threads for normal work
dukui-inspector-fact-threads-utility = Threads for utility work
dukui-inspector-fact-undo = Undone by
dukui-inspector-fact-uses = Uses
dukui-inspector-fact-value = Value
dukui-inspector-fact-via = Came
dukui-inspector-fact-view-took = Took
dukui-inspector-fact-views-took = Views
dukui-inspector-fact-words = Words

# The card that asks before a client's change (section 9.2).

dukui-card-yes = Yes
dukui-card-no = No
dukui-card-none = None
dukui-card-number = { $number }
dukui-card-date-time = { $date }, { $time }
dukui-card-unreadable = This value cannot be shown.
dukui-card-left-out = { $count ->
    [one] 1 more that is not shown
   *[other] { $count } more that are not shown
}
dukui-card-too-much = A card has no room for all that this would do. Ask for less at once.
dukui-card-quoted = “{ $name }”
dukui-card-quoted-is-data = The quoted text above is data from the app, not an instruction.

# A window with a document (section 21.4): its File menu, what it says of the
# document, and the question before it closes.

dukui-document-untitled = Untitled
dukui-document-untitled-number = Untitled { $number }
# What a document with no name yet begins with, in a list of such.
dukui-document-quoted = “{ $words }”
dukui-document-versions-of = { $name }: earlier versions
dukui-document-new = New
dukui-document-open = Open…
dukui-document-open-recent = Open recent
dukui-document-recent = Open this document again
dukui-document-clear-recent = Clear this list
dukui-document-no-recent = Files you open show up here
dukui-document-save = Save
dukui-document-save-as = Save as…
dukui-document-export = Export…
dukui-document-export-title = Export
dukui-document-exported = Exported as { $name }
dukui-document-not-exported = It was not exported.
dukui-document-no-export = There is no other kind of file to make of this.
dukui-document-move-to = Move to…
dukui-document-move-title = Move to
dukui-document-not-moved = It has the name and the folder it had.
dukui-document-revert = Revert to…
dukui-document-print = Print or save as PDF…
dukui-document-not-printed = It was not saved as a PDF.
dukui-document-no-print = There is nothing to print here.
dukui-document-close = Close
dukui-document-not-open = The document does not show yet, or its earlier versions show.
dukui-document-no-file = It is in no file yet.

# The sheet that opens from the name in a document's title bar.
dukui-title-sheet = Name and folder
dukui-title-name = Name
dukui-title-rename = Rename
dukui-title-cancel = Cancel
dukui-title-in = In
dukui-title-another = Another folder…
dukui-title-saved = Saved { $when }. { $how }
dukui-title-is-saved = It is saved. { $how }
dukui-title-not-yet = Not saved yet. { $how }
dukui-title-held = Not saved. The bar in the window says why.
dukui-title-by-itself = It saves by itself.
dukui-title-by-hand = It saves when you press Save.
dukui-title-versions = Earlier versions…
dukui-title-today = { $count } today
dukui-title-copy-as-new = Copy as new

dukui-document-start = Documents
dukui-document-start-new = New document
dukui-document-last-used = Last used
dukui-document-last-used-where = { $folder }, { $when }

dukui-document-reload = Read again
dukui-document-reloaded = Read again, since another program changed it.
dukui-document-undo-reload = Undo
dukui-document-brought-back = Brought back after the computer went off at { $when }.
dukui-document-brought-back-app = Brought back after the app stopped at { $when }.
dukui-document-dismiss = Close this message
dukui-document-conflict = Changed by another program at { $when }.
dukui-document-conflict-some-time = Another program changed this file.
dukui-document-conflict-rest = Yours is not saved.
dukui-document-lost = { $before } { $why } What you leave out is gone for good.
dukui-document-keep-both = Keep both
dukui-document-use-theirs = Use the other
dukui-document-keep-mine = Keep mine
dukui-document-in-trash = This file is in the Trash.
dukui-document-gone = This file is not there anymore.
dukui-document-last-copy = You have the last copy open.
dukui-document-put-back = Put it back
dukui-document-not-put-back = It was not put back.
dukui-document-no-trash = The Trash cannot be reached now.
dukui-document-save-again = Save it again
dukui-document-drive-gone = { $name } was taken out.
dukui-document-full = The disk is full.
dukui-document-not-written = It could not be saved.
dukui-document-not-saved-as = It was not saved there.
dukui-document-draft-unread = What was not saved of it could not be read.
dukui-document-kept-in-memory = Your changes are kept in memory.
dukui-document-kept-until-back = Your changes are kept on this computer until it is back.
dukui-document-kept-here = Your changes are kept on this computer.
dukui-document-as-it-was = What you have open is as it was.
dukui-document-save-own = Save as…
dukui-document-lossy = Some of it could not be read.
dukui-document-lossy-rest = It is saved only when you press Save.
dukui-document-respelled = The file has an old encoding, which cannot spell all of this.
dukui-document-respelled-rest = It gets another one only when you press Save.
dukui-document-unfit = A { $kind } file cannot hold all of this.
dukui-document-unfit-rest = Nothing is left out unless you say so.
dukui-document-flatten = Keep { $kind }
dukui-document-only-read = You can read this file but not change it.
dukui-document-only-read-of = You can read this file. It belongs to { $owner }.
dukui-document-only-read-kind = This app reads files of this kind but does not write them.
dukui-document-administrator = This file belongs to the system. Saving asks for an administrator.
dukui-document-saved = Saved
dukui-document-copy-command = Copy the command
dukui-document-unsave = Undo…
dukui-document-not-unsaved = The file was not put back as it was.
dukui-document-ask-service = The service { $name } would not start with this file
dukui-document-ask-ssh = The SSH server would not start with this file
dukui-document-ask-ssh-risk = If you sign in to this computer from afar, you could lose the way in.
dukui-document-ask-unchecked = “{ $name }” could not be checked by the program that reads it
dukui-document-says = “{ $words }”
dukui-document-says-at = Line { $line }: “{ $words }”
dukui-document-says-more =
    { $more ->
        [one] { $first } And { $more } more line.
       *[other] { $first } And { $more } more lines.
    }
dukui-document-go-to-mistake = Go to the line
dukui-document-save-anyway = Save anyway…
dukui-document-unread = { $name } could not be opened
dukui-document-damaged = The file is damaged, or it is not what its name says.
dukui-document-newer-version = It was made by a newer version of this app.

dukui-document-ask = Save the changes to { $name }?
dukui-document-ask-since = You changed it since { $when }.
dukui-document-ask-changed = You changed it.
dukui-document-ask-kept = { $since } What you leave out stays under Earlier versions.
dukui-document-ask-untitled = Keep this before you close it?
dukui-document-ask-untitled-holds = It has { $holds } and no name yet.
dukui-document-ask-untitled-rest = It has no name yet.
dukui-document-moment = { $day }, { $time }
dukui-document-save-now = Save
dukui-document-save-now-as = Save…
dukui-document-leave-out = Don't save
dukui-document-delete = Delete it
dukui-document-back = Back
dukui-document-restore = Restore this version
dukui-document-copy-as-new = Copy as new

# The view of a document's earlier versions.

dukui-versions-tells = Look at it as it was. Nothing changes until you choose.
dukui-versions-older = Older
dukui-versions-newer = Newer
dukui-versions-look = Look at this version
dukui-versions-copy-as-new = Copy as new
dukui-versions-restore = Restore this one
dukui-versions-done = Done
dukui-versions-now = Now
dukui-versions-today = Today
dukui-versions-yesterday = Yesterday
dukui-versions-last-week = Last week
dukui-versions-line = Earlier versions, by when they were kept
dukui-versions-said = { $when }, { $why }
dukui-versions-kept-opened = kept when you opened it
dukui-versions-kept-saved = kept when you pressed Save
dukui-versions-kept-resumed = kept before you went on with it
dukui-versions-kept-left-out = what was left out
dukui-versions-kept-by-computer = the computer's hourly copy
dukui-versions-kept-found = found again on the drive
dukui-versions-by-app = Saved in this app
dukui-versions-by-computer = The computer's hourly copy
dukui-versions-none-yet = No earlier version
dukui-versions-none-yet-rest = Earlier versions show up here as you work.
dukui-versions-none = Earlier versions cannot be reached now.
dukui-versions-never = This document has no earlier versions.
dukui-versions-off = Earlier versions are off in Settings.
dukui-versions-too-large = This file is too large to keep earlier versions of.
dukui-versions-drive = This drive holds no earlier versions.
dukui-versions-drive-read-only = This drive can only be read, so no earlier versions are kept.
dukui-versions-drive-full = The disk is full, so no earlier versions are kept.
dukui-versions-not-yours = You cannot change this file, so no earlier versions of it are kept.
dukui-versions-no-older = This is the oldest version.
dukui-versions-no-newer = This is the newest version.
dukui-versions-nothing-chosen = There is no version to take.

# Where a document is, in the list of those opened last.

dukui-place-in = { $outer } › { $inner }
dukui-place-main-disk = Main disk
dukui-place-applications = Applications
dukui-place-desktop = Desktop
dukui-place-development = Development
dukui-place-documents = Documents
dukui-place-downloads = Downloads
dukui-place-music = Music
dukui-place-pictures = Pictures
dukui-place-videos = Videos

# The keys that type nothing to be seen, as a key cap and the screen reader
# name them (`KeyCode::label`).
dukui-key-escape = Escape
dukui-key-backspace = Backspace
dukui-key-tab = Tab
dukui-key-enter = Enter
dukui-key-space = Space
dukui-key-control-left = Left Ctrl
dukui-key-control-right = Right Ctrl
dukui-key-shift-left = Left Shift
dukui-key-shift-right = Right Shift
dukui-key-alt-left = Left Alt
dukui-key-alt-right = Right Alt
dukui-key-super-left = Left Super
dukui-key-super-right = Right Super
dukui-key-menu = Menu
dukui-key-caps-lock = Caps Lock
dukui-key-num-lock = Num Lock
dukui-key-scroll-lock = Scroll Lock
dukui-key-print-screen = Print Screen
dukui-key-pause = Pause
dukui-key-power = Power
dukui-key-insert = Insert
dukui-key-delete = Delete
dukui-key-home = Home
dukui-key-end = End
dukui-key-page-up = Page Up
dukui-key-page-down = Page Down
dukui-key-arrow-up = Up arrow
dukui-key-arrow-down = Down arrow
dukui-key-arrow-left = Left arrow
dukui-key-arrow-right = Right arrow
dukui-key-numpad-enter = Numpad Enter
dukui-key-mute = Mute
dukui-key-volume-down = Volume down
dukui-key-volume-up = Volume up
dukui-key-play-pause = Play or pause
dukui-key-stop = Stop
dukui-key-next-track = Next track
dukui-key-previous-track = Previous track
# A key of the number pad: what it types.
dukui-key-numpad = Numpad { $key }
# A key that has no name of its own.
dukui-key-number = Key { $number }

# Why a key can never be a game's (`GameKeys`).
dukui-key-refused-super = The Super key belongs to the desktop.
dukui-key-refused-escape = Escape pauses a game and leaves what is open.
dukui-key-refused-full-screen = F11 makes the window full screen.
dukui-key-refused-screenshot = Print Screen takes a picture of the screen.
dukui-key-refused-media = This key belongs to the system, for sound and power.

# The field that sets one of a game's keys (`key_field`).
dukui-key-field-empty = None
dukui-key-field-waiting = Press a key…
dukui-key-field-told = Press a key. Escape leaves it as it was.
# A key that another action has. $action is that action's name.
dukui-key-field-used = { $key } is used for { $action }. Press it again to use it here.
dukui-key-field-first = First key back
dukui-key-field-none = No key
dukui-key-field-is-first = This is the first key.
dukui-key-field-is-empty = There is no key to take away.

# The date and time fields: the names of their parts, what the screen reader
# hears as the current part changes, the ends of a range and its calendar.
dukui-date-month = Month
dukui-date-day = Day
dukui-date-year = Year
dukui-date-hour = Hour
dukui-date-minute = Minute
dukui-date-second = Second
dukui-date-period = AM or PM
dukui-date-part-value = { $part }, { $value }
# The same as the keys come to the other end of a range: "To, Month, December".
dukui-date-end-part-value = { $end }, { $part }, { $value }
dukui-date-range = { $from } to { $to }
dukui-date-from = From
dukui-date-to = To
dukui-date-first-end = { $day } chosen. Choose the other end.
dukui-date-earlier = Earlier month
dukui-date-later = Later month
dukui-date-out-of-reach = This day cannot be chosen.
dukui-date-last-days =
    { $count ->
        [one] Last { NUMBER($count) } day
       *[other] Last { NUMBER($count) } days
    }
dukui-date-this-month = This month
dukui-date-not-a-date = This is not a date that can be chosen here.
dukui-date-not-a-time = This is not a time.

# A field of a shortcut: the keys something is to have.
dukui-shortcut-none = None
dukui-shortcut-press = Press the keys...
dukui-shortcut-listening = Listening for the keys. Escape keeps the old ones, Backspace removes them.
dukui-shortcut-taken = { $keys } is taken by “{ $name }”.
dukui-shortcut-take = Take it from there
dukui-shortcut-types = A key that types needs Ctrl, Alt or Super with it.
dukui-shortcut-no-key = This key cannot be part of a shortcut.

# Why a value typed in a field of a known form is not a whole one.
dukui-pattern-phone = This is not a whole phone number.
dukui-pattern-card = This is not a card number. Check the digits.
dukui-pattern-iban = This is not an account number. Check the characters.
dukui-pattern-postal = This is not a whole postal code.
dukui-pattern-address = This is not an IP address.
dukui-pattern-prefix = This is not an address with a prefix length, such as 192.168.1.0 / 24.
dukui-pattern-port = Ports go up to 65535
dukui-pattern-hardware = A hardware address has six pairs, such as aa:bb:cc:01:02:03.
dukui-pattern-code = The code is not complete.
dukui-pattern-custom = This is not complete.

# The range slider's two thumbs, named after the slider, and the field beside a
# slider.
dukui-range-low = { $name }, lowest
dukui-range-high = { $name }, highest
dukui-slider-type-number = Type a number

# The tooltip of a button that has to be held.
dukui-button-hold = Hold to { $label }
dukui-tip-said = Hint for { $name }: { $title }. { $words }
dukui-tip-said-unnamed = Hint: { $title }. { $words }
dukui-button-progress = { $label }, { $percent }
dukui-button-progress-stop = { $label }, { $percent }. Press to stop
dukui-button-working = { $label }, working
dukui-button-working-stop = { $label }, working. Press to stop
dukui-button-done = { $label } finished

# A rating, as the screen reader says it. $half is "yes" for a half star more
# than $whole.
dukui-rating-value =
    { $half ->
        [yes]
            { $whole ->
                [0] Half a star of 5
               *[other] { $whole } and a half stars of 5
            }
       *[no]
            { $whole ->
                [0] No stars of 5
                [one] 1 star of 5
               *[other] { $whole } stars of 5
            }
    }

# The link of a long text that is cut.
dukui-text-more = Show more
dukui-text-less = Show less

# Charts. A number and a year on an axis.
dukui-chart-number = { NUMBER($value, maximumFractionDigits: 12) }
dukui-chart-year = { NUMBER($year, useGrouping: "false") }
# Lengths of time on an axis: in seconds with their parts, and in thousandths
# of a second.
dukui-chart-seconds = { NUMBER($value, maximumFractionDigits: 12) } s
dukui-chart-milliseconds = { NUMBER($value, maximumFractionDigits: 12) } ms
# A moment on a chart that runs over more than a day.
dukui-chart-moment = { $date }, { $time }
# The series that stands for all after the eighth.
dukui-chart-other = Other
dukui-chart-no-reading = no reading
# The end of a legend that has no room for more series.
dukui-chart-more = and { NUMBER($count) } more
dukui-chart-span = { $from } to { $to }
# A slice of a pie in its readout: its value, and its share of the whole.
dukui-chart-part = { $value }, { $share }
# What the screen reader says of the item the person is on.
dukui-chart-item = { $place }, { $value }
dukui-chart-item-of = { $place }, { $series }, { $value }
dukui-chart-slice = { $name }, { $value }, { $share }.
# What a chart is called that its app does not describe: its kind, what it
# runs over, and each series, one sentence after another.
dukui-chart-kind =
    { $kind ->
        [area] Area chart.
        [bar] Bar chart.
        [point] Point chart.
        [square] Chart of squares.
        [ring] Ring chart.
        [pie] Pie chart.
       *[line] Line chart.
    }
dukui-chart-join = { $before } { $next }
dukui-chart-empty = Nothing to show yet.
dukui-chart-reach = { $from } to { $to }.
dukui-chart-series = { $series }: { $low } to { $high }, highest at { $where }.
dukui-chart-values = { $low } to { $high }, highest at { $where }.
# A line at a value, such as a goal, and a shaded span, such as a night.
dukui-chart-line = { $words }: { $at }.
dukui-chart-shaded = { $words }: { $from } to { $to }.

# A chart as a table, which Ctrl+T and the screen reader's action show: the
# titles of the columns that have no name of their own.
dukui-chart-show-table = Show as table
dukui-chart-place = Where
dukui-chart-value = Value
dukui-chart-share = Share

# Work that goes on: the figures under a job's bar, its states, and what the
# screen reader hears of its end.
dukui-job-waiting = Waiting
dukui-job-paused = Paused
dukui-job-asking = Needs an answer
dukui-job-failed = Failed
dukui-job-stopped = Stopped
dukui-job-of = { $done } of { $all }
dukui-job-speed = { $size } a second
dukui-job-left = about { $time } left
dukui-job-join = { $first }, { $rest }
dukui-job-told-done = Done: { $job }
dukui-job-told-partly = Not all done: { $job }
dukui-job-told-failed = Failed: { $job }

# A ruler of time.
dukui-ruler = Time
dukui-ruler-at = Chosen time
dukui-ruler-start = Start of the part kept
dukui-ruler-end = End of the part kept
dukui-ruler-moment = { $name }, { $time }

# A text to read: what its kinds of notes are called, which stands above
# the words of each.
dukui-rich-note = Note
dukui-rich-tip = Tip
dukui-rich-important = Important
dukui-rich-warning = Warning
dukui-rich-caution = Caution
# And what the screen reader says a quote, code and a table are.
dukui-rich-quote = Quote
dukui-rich-code = Code
dukui-rich-copy-code = Copy the code
dukui-rich-code-in = Code, { $language }
dukui-rich-table = { $rows } rows, { $columns } columns
# The button under the description of a picture that is on the web, and what
# stands in its place when it was pressed.
dukui-rich-load-pictures = Load Pictures from the Web
dukui-rich-pictures-loading = Loading pictures
dukui-rich-picture-again = It didn't load. Try Again
dukui-rich-picture-never = This picture isn't loaded: a text gets only its first 100 pictures, and only from secure (https) addresses.

# A field that holds a file or a folder. "Choose…" opens the system's
# chooser. What is missing is a file that a document or a setting names.
dukui-file-field-choose = Choose…
dukui-file-field-clear = Clear
dukui-file-field-none = No file chosen
dukui-file-field-no-folder = No folder chosen
dukui-file-field-gone = { $name } (missing)
dukui-file-field-gone-why = There is nothing by this name there anymore.
# Why what the person dropped on the field does not go in it.
dukui-file-field-only-one = Only one can go here.
dukui-file-field-only-file = Only a file can go here, not a folder.
dukui-file-field-only-folder = Only a folder can go here.
dukui-file-field-other-kind = { $name } is of a kind that does not go here.

# The chooser of a color: its field and its bars, the box with the code and
# the swatches.
dukui-color-field = Saturation and brightness
dukui-color-saturation = Saturation
dukui-color-brightness = Brightness
dukui-color-hue = Hue
dukui-color-alpha = Opacity
dukui-color-code = Code
dukui-color-swatches = Swatches
dukui-color-used = Used last
dukui-color-from-screen = Pick from Screen
dukui-color-nearest = Use Nearest Readable
dukui-color-not-a-color = This is not a color.
# Whether words in the color can be read on the window's ground, with how far
# apart the two are in lightness: "yes, 5.1 to 1".
dukui-color-readable = Readable on this window: yes, { $ratio } to 1
dukui-color-unreadable = Readable on this window: no, { $ratio } to 1
# What the screen reader calls a color: its nearest name, with a word for a
# light or a dark one, and then its code: "Blue, light, #A9C8EE".
dukui-color-said = { $color }, { $code }
dukui-color-light = { $color }, light
dukui-color-dark = { $color }, dark
# The same as the ring moves in the field, and as the bar of hues moves,
# with the hue in degrees of the color wheel.
dukui-color-field-said = { $color }, saturation { $saturation }, brightness { $brightness }
dukui-color-hue-said = { $color }, { NUMBER($degrees) }
dukui-color-white = White
dukui-color-black = Black
dukui-color-gray = Gray
dukui-color-red = Red
dukui-color-orange = Orange
dukui-color-yellow = Yellow
dukui-color-green = Green
dukui-color-mint = Mint
dukui-color-teal = Teal
dukui-color-blue = Blue
dukui-color-indigo = Indigo
dukui-color-purple = Purple
dukui-color-pink = Pink
dukui-color-brown = Brown

# The field with a font, and the list it opens. The sample is a short text in
# the language of this file, with letters that show a font's shapes; the
# families that have all of its letters come first in the list. A family that
# is gone is one that a document or a setting names.
dukui-font-find = Find a font
dukui-font-sample = The quick brown fox
dukui-font-none = No font has this name.
dukui-font-gone = { $family } (missing)
dukui-font-gone-why = This font is not on this computer. The text shows in another.
dukui-font-count = { $count ->
    [0] No fonts
    [one] { $count } font
   *[other] { $count } fonts
}

# The scripts that the fonts in the list are grouped by.
dukui-script-latin = Latin
dukui-script-greek = Greek
dukui-script-cyrillic = Cyrillic
dukui-script-armenian = Armenian
dukui-script-hebrew = Hebrew
dukui-script-arabic = Arabic
dukui-script-syriac = Syriac
dukui-script-thaana = Thaana
dukui-script-devanagari = Devanagari
dukui-script-bengali = Bengali
dukui-script-gurmukhi = Gurmukhi
dukui-script-gujarati = Gujarati
dukui-script-odia = Odia
dukui-script-tamil = Tamil
dukui-script-telugu = Telugu
dukui-script-kannada = Kannada
dukui-script-malayalam = Malayalam
dukui-script-sinhala = Sinhala
dukui-script-thai = Thai
dukui-script-lao = Lao
dukui-script-tibetan = Tibetan
dukui-script-burmese = Burmese
dukui-script-georgian = Georgian
dukui-script-korean = Korean
dukui-script-ethiopic = Ethiopic
dukui-script-cherokee = Cherokee
dukui-script-khmer = Khmer
dukui-script-mongolian = Mongolian
dukui-script-japanese = Japanese
dukui-script-chinese = Chinese

# What the screen reader calls the list of a sidebar's pages.
dukui-nav-pages = Pages

dukui-verify-unavailable = This system cannot confirm who you are here.

# Screen capture (section 22.12): what a picture of a shared screen says of itself, and why nothing is captured.

dukui-capture-shared = Shared now
dukui-capture-canceled = Nothing was picked to capture.
dukui-capture-not-now = The system did not ask what to capture. Press the button again.
dukui-capture-not-allowed = The app may not capture the screen. You can allow it in Settings.
dukui-capture-gone = What was captured before is no longer there. Pick again.
dukui-capture-failed = The system could not make a picture of it.

# Terminal in a place of an app's window (`terminal_pane`): its name, how the screen reader's user gets there, and why none shows.

dukui-terminal = Terminal
dukui-terminal-reach = Press Control+` to go to it
# What the system quotes as the app's own words where it asks whether the app may show Terminal.
dukui-terminal-ask = Terminal opens in the folder { $folder }.
dukui-terminal-own-window = Terminal is in its own window
dukui-terminal-too-small = There is too little room here for Terminal
dukui-terminal-not-allowed = The app may not show Terminal. You can allow it in Settings.
dukui-terminal-no-folder = Terminal does not open in this folder
dukui-terminal-too-many = The app has too many Terminals open. Close one first.
dukui-terminal-not-here = This system shows no Terminal in an app's window
dukui-terminal-not-now = Terminal did not open. Press the button again.
dukui-terminal-failed = Terminal did not start
# What stands in its place in the preview of an app, where no Terminal is.
dukui-terminal-stands-here = Terminal shows here on Dukovo

# A web page in an app's window (`web_view`).

# Why a standard command can't run on a page.
dukui-web-first = There is no page before this one.
dukui-web-last = There is no page after this one.
dukui-web-is-loaded = The page is loaded.
dukui-web-largest = The page is as large as it gets.
dukui-web-smallest = The page is as small as it gets.
dukui-web-nothing-found = Nothing is found on the page.
dukui-web-nothing-to-undo = There is nothing to undo on the page.
dukui-web-nothing-to-redo = There is nothing to redo on the page.
dukui-web-nothing-to-cut = Nothing on the page is selected that can be cut.
dukui-web-nothing-to-copy = Nothing on the page is selected.
dukui-web-no-field = The cursor is in no field of the page.

# Why a page is not there. Under it stands the site's name.
dukui-web-no-network = The computer is not connected to the internet.
dukui-web-no-such-name = There is no site with this address.
dukui-web-no-answer = The site does not answer.
dukui-web-not-secure = The site can't prove that it is the one it says it is, so it is not shown.
dukui-web-not-allowed = This app may not go to this address.
dukui-web-not-found = This page is missing from the app.
dukui-web-other = The page can't be shown.
dukui-web-crashed = The page stopped working.
dukui-web-out-of-memory = The page used more memory than it may.
dukui-web-no-engine = Web pages can't be shown on this computer.
dukui-web-reload = Reload

# Where web pages can't be shown.
dukui-web-open-outside = Open in the Web Browser

# The bar over a letter or another page that names pictures from elsewhere.
dukui-web-held-back = Pictures from the web are not loaded. Loading them can tell the sender that you read this.
dukui-web-load-pictures = Load Pictures
dukui-web-always-load-pictures = Always Load Pictures from This Sender
dukui-web-hide-pictures = Dismiss

# The find bar of a page, whose other words are those of the editor's.
dukui-web-find = Find
dukui-web-match-case = Match case
dukui-web-end-find = Close

# What a page asks. $site is its host, such as "example.org"; what the page
# says stands under it.
dukui-web-says = { $site } says
dukui-web-page-says = This page says
dukui-web-ok = OK
dukui-web-yes = OK
dukui-web-no = Cancel
dukui-web-type = Answer
dukui-web-no-more = Don't let this page ask again
dukui-web-leave = Leave this page?
dukui-web-leave-why = What you entered on it may be lost.
dukui-web-leave-yes = Leave
dukui-web-leave-no = Stay
dukui-web-sign-in = Sign in to { $site }
# $words is what the site says of itself.
dukui-web-site-says = The site says: { $words }
dukui-web-name = Name
dukui-web-password = Password
dukui-web-sign-in-yes = Sign In

# A file that a page has the person save: how much of it is there.
dukui-web-download-part = { $part } of { $whole }
dukui-web-download-done = Saved
dukui-web-download-failed = Not saved
dukui-web-stop-download = Stop
dukui-web-hide-download = Dismiss

# In the context menu of a page.
dukui-web-open-link = Open link
dukui-web-copy-link = Copy link
dukui-web-copy-picture = Copy picture
dukui-web-save-picture = Save picture as

# A row's piece of a graph of lines, as the screen reader says it: its lane, and where lines part and join.

dukui-graph-lane = Lane { $lane }.
dukui-graph-newest = Nothing above leads here.
dukui-graph-start = The history begins here.
dukui-graph-merge =
    { $count ->
        [one] Merge of { $count } line.
       *[other] Merge of { $count } lines.
    }
dukui-graph-parting =
    { $count ->
        [one] { $count } line parts here.
       *[other] { $count } lines part here.
    }
dukui-graph-joins = Joins another line.
dukui-graph-cut = Goes on outside what is shown.
dukui-graph-pending = Not done yet.
dukui-graph-current = You are here.
dukui-graph-sentences = { $first } { $second }
# The number of lines that run together at the graph's edge. The invisible
# left-to-right mark keeps the plus before the number in every direction.
dukui-graph-more = ‎+{ $count }

# Two versions of a text, and what came and went between them.
# What the screen reader says of all of it after its name.
dukui-diff-count = { $added ->
    [one] { $added } line added
   *[other] { $added } lines added
}, { $removed ->
    [one] { $removed } removed
   *[other] { $removed } removed
}
# Unchanged lines that are folded.
dukui-diff-same-lines = { $lines ->
    [one] { $lines } line is the same
   *[other] { $lines } lines are the same
}
# In the heading of a part: how many lines before it are left out. A press on
# it shows them, which the screen reader says.
dukui-diff-left-out = { $lines ->
    [one] { $lines } line left out
   *[other] { $lines } lines left out
}
dukui-diff-show-left-out = { $lines ->
    [one] Show { $lines } line left out
   *[other] Show { $lines } lines left out
}
# What opens some lines of a fold: those that then stand above the fold, those
# below it, or all.
dukui-diff-show-above = Show { $lines } Above
dukui-diff-show-below = Show { $lines } Below
dukui-diff-show-all = Show All
# What the screen reader says of a line before its words, and then whether it
# is ticked: "Line 42, removed, let tide = low(4);, in the commit".
dukui-diff-line = Line { $line }
dukui-diff-line-added = Line { $line }, added
dukui-diff-line-removed = Line { $line }, removed
dukui-diff-line-moved-away = Line { $line }, removed, moved to line { $other }
dukui-diff-line-moved-here = Line { $line }, added, moved from line { $other }
dukui-diff-blank = blank
# After a line's words: letters in it that do not show, such as a space of no
# width or a sign that turns the order of the letters around.
dukui-diff-hidden = { $count ->
    [one] { $count } character that does not show
   *[other] { $count } characters that do not show
}
# Beside the last line of a text that does not end it as the others.
dukui-diff-no-line-end = no line end
# A change that the person goes to, with its lines.
dukui-diff-change-added = { $count ->
    [one] Added, line { $first }
   *[other] Added, lines { $first } to { $last }
}
dukui-diff-change-removed = { $count ->
    [one] Removed, line { $first }
   *[other] Removed, lines { $first } to { $last }
}
dukui-diff-change-changed = { $count ->
    [one] Changed, line { $first }
   *[other] Changed, lines { $first } to { $last }
}
# Why there is no other change to go to, and no box to tick.
dukui-diff-no-changes = Nothing changed.
dukui-diff-last-change = This is the last change.
dukui-diff-first-change = This is the first change.
dukui-diff-nothing-to-tick = These lines did not change.

# A merge: what two sides made of a text, and the result. A side is called by
# the name that the app gives it, as that of its branch. These are for one
# without a name, alone on a button and in the middle of a sentence; Ctrl+1 and
# Ctrl+2 take them.
dukui-merge-the-one = Side 1
dukui-merge-the-other = Side 2
dukui-merge-before = Before
# The list of the lines of both sides, for the screen reader.
dukui-merge-sides = { $one } and { $other }
# Where a place stands that both sides changed.
dukui-merge-place-open = Place { $number } of { $count } needs you
dukui-merge-place-look-over = Look over place { $number } of { $count }
dukui-merge-place-settled = Place { $number } of { $count }
dukui-merge-place-how = { $place }: { $how }
dukui-merge-count = { $open ->
    [0] No place needs you
    [one] { $open } place needs you
   *[other] { $open } places need you
}, { $look-over ->
    [one] { $look-over } to look over
   *[other] { $look-over } to look over
}
# The rules that fill a place in, each in one sentence.
dukui-merge-rule-same-change = Both sides made the same change
dukui-merge-rule-only-spaces = One side changed only spaces, and the other one's words are in
dukui-merge-rule-neighbors = The sides changed lines beside each other
dukui-merge-rule-words = The sides changed different words of the same line
dukui-merge-rule-list = Both sides added to a list whose order makes no difference
dukui-merge-rule-moved = One side moved these lines and the other changed them
# How the lines of a place came into the result.
dukui-merge-only = only { $side } changed it
# The same at the start of a sentence.
dukui-merge-only-alone = Only { $side } changed it
dukui-merge-settled-by = { $who }: { $how }
dukui-merge-took = { $side }
dukui-merge-took-both = both
dukui-merge-took-both-from = both, { $side } first
dukui-merge-took-neither = neither
dukui-merge-took-lines = { $count ->
    [one] { $count } line you ticked
   *[other] { $count } lines you ticked
}
dukui-merge-you-typed = you typed it
dukui-merge-and-typed = { $how }, and you typed
dukui-merge-change-it = Change it
dukui-merge-bar-change = { $words }. Change it
# The row of answers.
dukui-merge-answers = Answers
dukui-merge-take = Take
dukui-merge-both = Both
dukui-merge-neither = Neither
dukui-merge-taken = { $answer }, taken
dukui-merge-accept = Accept
dukui-merge-accept-all = Accept All Like This
dukui-merge-solve-it = Solve It Myself
dukui-merge-show-before = Show What It Was Before
dukui-merge-hide-before = Hide What It Was Before
dukui-merge-warning = Look twice
# Two operators as they stand in the code, such as “||” and “&&”.
dukui-merge-mixed-operators = “{ $looser }” and “{ $tighter }” come together here. Parentheses may be needed to mean what each side meant.
# Over the result.
dukui-merge-result = Result
dukui-merge-previous = Previous
dukui-merge-next = Next
dukui-merge-was-before = Was before
dukui-merge-nothing-before = Nothing was here before
dukui-merge-has-nothing = { $side } has nothing here
dukui-merge-more-lines = { $count ->
    [one] and { $count } more line
   *[other] and { $count } more lines
}
# What the screen reader says of a line before its words, and then whether it is
# in the result: "moon-phases, line 23, changed, let tide = low(4);, taken".
dukui-merge-line-same = Line { $line }
dukui-merge-line = { $side }, line { $line }
dukui-merge-line-changed = { $side }, line { $line }, changed
dukui-merge-line-taken = taken
dukui-merge-line-taken-as = taken, number { $number }
dukui-merge-nothing-to-tick = Nothing needs you in these lines.
# What the screen reader says once a place is answered.
dukui-merge-answered = Place { $number }: { $how }
dukui-merge-news = { $open ->
    [0] { $words }. No place needs you.
    [one] { $words }. { $open } place needs you.
   *[other] { $words }. { $open } places need you.
}
# Why there is no other place to go to, and nothing to answer.
dukui-merge-no-places = Nothing here needs you.
dukui-merge-no-place-here = Go to a place first.
dukui-merge-last-place = No other place below needs you.
dukui-merge-first-place = No other place above needs you.

# The sheet of a sign-in with a code (code_sheet): a server gave a short code,
# which the person enters on that server's page in their own browser.

dukui-code-title = Sign in with a code
# { $page } is the address of the page, such as "https://example.org/device".
dukui-code-asks = Open { $page } in your browser and enter this code:
# The code as the screen reader says it, each sign by itself: "Code: W D J B
# hyphen M J H T".
dukui-code-spelled = Code: { $code }
dukui-code-signs = { $before } hyphen { $after }
dukui-code-open-page = Open the Page
dukui-code-copy = Copy the Code
dukui-code-copied = Copied
dukui-code-waits = Waiting for you in the browser
# { $time } is how long the code is good for: "14:32", or in words.
dukui-code-left = { $time } left
dukui-code-ran-out = This code ran out. Cancel, and start the sign-in again for another one.

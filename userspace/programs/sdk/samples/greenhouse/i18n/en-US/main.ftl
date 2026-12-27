app-name = Greenhouse

# The places in the list at the left, and the headings of their pages.
place-days = Days
place-beds = Beds
place-settings = Settings
place-help = Help
greenhouse-show = Show a page
greenhouse-show-settings = Settings
greenhouse-show-help = Help

days-chart = The coldest and the warmest of each day
days-coldest = Coldest
days-warmest = Warmest
days-limit = Too warm
days-over = { $count ->
    [0] No day was too warm.
    [one] One day was too warm.
   *[other] { $count } days were too warm.
}

beds-name = Bed
beds-moisture = Moisture
beds-dry = { $moisture }, dry
beds-none = There are no beds. Ctrl+Z puts back what you removed.
beds-nothing-picked = Pick a bed first.
beds-nothing-dry = What you picked is wet already.

# A command's message is its button. `.card` is what the person reads when an
# AI client asks for it.
house-water = Water
    .tooltip = Water the beds you picked
    .card = Water { $beds }
house-remove = Remove
    .tooltip = Take the beds you picked off the list
    .card = Take { $beds } off the list
house-query-beds = The beds
    .card = the beds and how moist they are

# `.keywords` are other words that people look for a setting with.
prefs-limit = Too warm from (°C)
    .keywords = temperature, hot, limit, warning
prefs-show-limit = Show the limit in the chart
    .keywords = line, too warm

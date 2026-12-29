-- The weather, from Open-Meteo (no key). Not on the bar by default: copy this file into %APPDATA%/Tileshell/widgets, put your own place below,
-- and add "weather" to your layout.lua.
local place = { name = "London", latitude = 51.51, longitude = -0.13 }

local url = "https://api.open-meteo.com/v1/forecast"
  .. "?latitude=" .. place.latitude .. "&longitude=" .. place.longitude .. "&timezone=auto"
  .. "&current=temperature_2m,apparent_temperature,relative_humidity_2m,wind_speed_10m,weather_code"
  .. "&daily=weather_code,temperature_2m_max,temperature_2m_min,precipitation_probability_max"
  .. "&forecast_days=6&wind_speed_unit=kmh"

-- Refreshes every 15 minutes.
local weather = source.http { url = url, every = 900 }

local DESCRIPTIONS = {
  [0] = "Clear sky",
  [1] = "Mainly clear",
  [2] = "Partly cloudy",
  [3] = "Overcast",
  [45] = "Fog",
  [48] = "Rime fog",
  [51] = "Light drizzle",
  [53] = "Drizzle",
  [55] = "Dense drizzle",
  [56] = "Freezing drizzle",
  [57] = "Freezing drizzle",
  [61] = "Light rain",
  [63] = "Rain",
  [65] = "Heavy rain",
  [66] = "Freezing rain",
  [67] = "Freezing rain",
  [71] = "Light snow",
  [73] = "Snow",
  [75] = "Heavy snow",
  [77] = "Snow grains",
  [80] = "Light showers",
  [81] = "Showers",
  [82] = "Violent showers",
  [85] = "Snow showers",
  [86] = "Heavy snow showers",
  [95] = "Thunderstorm",
  [96] = "Thunderstorm with hail",
  [99] = "Thunderstorm with hail",
}

local ICONS = {
  [0] = "sun",
  [1] = "sun",
  [2] = "cloud-sun",
  [3] = "cloud",
  [45] = "cloud-fog",
  [48] = "cloud-fog",
  [51] = "cloud-drizzle",
  [53] = "cloud-drizzle",
  [55] = "cloud-drizzle",
  [56] = "cloud-drizzle",
  [57] = "cloud-drizzle",
  [61] = "cloud-rain",
  [63] = "cloud-rain",
  [65] = "cloud-rain",
  [66] = "cloud-rain",
  [67] = "cloud-rain",
  [71] = "cloud-snow",
  [73] = "cloud-snow",
  [75] = "cloud-snow",
  [77] = "cloud-snow",
  [80] = "cloud-rain",
  [81] = "cloud-rain",
  [82] = "cloud-rain",
  [85] = "cloud-snow",
  [86] = "cloud-snow",
  [95] = "cloud-lightning",
  [96] = "cloud-lightning",
  [99] = "cloud-lightning",
}

local DAY_NAMES = { "Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday" }
local MONTH_OFFSETS = { 0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4 }

local function icon_for(code)
  return ICONS[code] or "cloud"
end

local function describe(code)
  return DESCRIPTIONS[code] or "—"
end

-- Day of week (0 is Sunday) from a YYYY-MM-DD date.
local function weekday(year, month, day)
  if month < 3 then year = year - 1 end
  return (year + math.floor(year / 4) - math.floor(year / 100) + math.floor(year / 400)
    + MONTH_OFFSETS[month] + day) % 7
end

local function read()
  local data = weather.json
  if type(data) ~= "table" then return nil end
  local current = data.current
  local daily = data.daily
  if type(current) ~= "table" or type(daily) ~= "table" then return nil end
  if type(current.temperature_2m) ~= "number" then return nil end
  return current, daily
end

local function temp_text(value)
  return format("%d°", round(value))
end

return {
  view = function()
    local current = read()
    if not current then return nil end
    return {
      icon(icon_for(current.weather_code), { size = 15, color = "accent" }),
      text(temp_text(current.temperature_2m), { tabular = true }),
    }
  end,

  panel = {
    width = 324,
    view = function()
      local current, daily = read()

      local code = current.weather_code
      local times = daily.time or {}
      local codes = daily.weather_code or {}
      local maxes = daily.temperature_2m_max or {}
      local mins = daily.temperature_2m_min or {}
      local chances = daily.precipitation_probability_max or {}

      -- The next five days, after today.
      local forecast = {}
      for i = 2, math.min(#times, 6) do
        local year, month, day = tostring(times[i]):match("^(%d+)-(%d+)-(%d+)$")
        local name = year and DAY_NAMES[weekday(tonumber(year), tonumber(month), tonumber(day)) + 1] or ""
        local chance = tonumber(chances[i]) or 0
        local row_items = { gap = 10, align = "center" }
        row_items[#row_items + 1] = text(name, { grow = 1, weight = 500 })
        row_items[#row_items + 1] = text(round(chance) .. "%", {
          size = 12, color = "dim", width = 34, justify = "end", tabular = true,
        })
        row_items[#row_items + 1] = icon(icon_for(codes[i]), { size = 16 })
        row_items[#row_items + 1] = text(temp_text(maxes[i] or 0), {
          width = 32, justify = "end", weight = 600, tabular = true,
        })
        row_items[#row_items + 1] = text(temp_text(mins[i] or 0), {
          width = 32, justify = "end", color = "dim", tabular = true,
        })
        forecast[#forecast + 1] = row(row_items)
      end

      local items = {
        gap = 12,
        row {
          align = "center",
          text(place.name, { size = 17, weight = 600 }),
        },
        column {
          align = "center",
          gap = 2,
          fill = "fill",
          radius = 20,
          pad = { 16, 14 },
          row {
            align = "center",
            gap = 12,
            icon(icon_for(code), { size = 40, color = "accent" }),
            text(temp_text(current.temperature_2m), { size = 44, weight = 600, tabular = true }),
          },
          text(describe(code), { size = 15, weight = 500 }),
          text("Feels like " .. temp_text(current.apparent_temperature), { size = 13, color = "dim" }),
        },
        row {
          gap = 10,
          column {
            grow = 1,
            gap = 2,
            fill = "fill",
            radius = 20,
            pad = { 14, 12 },
            row {
              gap = 6,
              align = "center",
              icon("droplet", { size = 14, color = "dim" }),
              text("Humidity", { size = 12, color = "dim" }),
            },
            text(round(current.relative_humidity_2m) .. "%", { size = 20, weight = 600, tabular = true }),
          },
          column {
            grow = 1,
            gap = 2,
            fill = "fill",
            radius = 20,
            pad = { 14, 12 },
            row {
              gap = 6,
              align = "center",
              icon("wind", { size = 14, color = "dim" }),
              text("Wind", { size = 12, color = "dim" }),
            },
            text(round(current.wind_speed_10m) .. " km/h", { size = 20, weight = 600, tabular = true }),
          },
        },
      }

      if #forecast > 0 then
        local card_items = { gap = 8, fill = "fill", radius = 20, pad = { 14, 12 } }
        for _, forecast_row in ipairs(forecast) do
          card_items[#card_items + 1] = forecast_row
        end
        items[#items + 1] = column(card_items)
      end

      return items
    end,
  },
}

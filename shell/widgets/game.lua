-- The game that runs. While it is in front, the bars show only what `game` in layout.lua names.
local game, card, clock = source.game(), source.graphics(), source.clock()
local gpu, memory = source.gpu(), source.memory()

local function played(long)
  local m = math.max(0, (clock.unix - (game.since or clock.unix)) // 60)
  if m < 60 then return m .. (long and " minutes" or " min") end
  return m // 60 .. " h " .. m % 60 .. " min"
end

local function warmth(t) return t >= 83 and "bad" or t >= 75 and "warn" or "good" end

local function dial(name, value, words, tint)
  return column { gap = 8, align = "center", pad = { 0, 14 }, radius = 20, fill = "fill",
    ring(value, { size = 62, color = tint, text(words, { size = 15, weight = 600, tabular = true }) }), text(name, { size = 12, color = "dim" }) }
end

return {
  view = function()
    if not game.running then return nil end
    if not game.front then return { gap = 8, icon("gamepad-2", { size = 15, color = "good" }), text(game.name) } end
    return { gap = 10, icon("gamepad-2", { size = 15, color = "good" }), text(played(), { weight = 600, tabular = true }),
      card.temperature and icon("thermometer", { size = 14, color = warmth(card.temperature) }) or nil,
      card.temperature and text(card.temperature .. "°", { weight = 600, tabular = true }) or nil }
  end,

  panel = {
    width = 320,
    view = function()
      if not game.running then return nil end
      local t = card.temperature
      return { gap = 14,
        column { gap = 2, pad = { 4, 0 }, text(game.name or "Game", { size = 17, weight = 600 }), text("Running for " .. played(true), { size = 12, color = "dim" }) },
        grid { columns = 3, gap = 10,
          dial("Card", t or 0, t and t .. "°" or "–", t and warmth(t) or "dim"),
          dial("Graphics", gpu.percent or 0, gpu.percent and gpu.percent .. "%" or "–", "accent"),
          dial("Memory", memory.percent or 0, (memory.percent or 0) .. "%", "accent") } }
    end,
  },
}

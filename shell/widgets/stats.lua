-- Processor, graphics and memory. Click for their last minute and a half. What Windows does not count here is left out.
local cpu, gpu, memory, disk = source.cpu(), source.gpu(), source.memory(), source.disk()

local function gauge(name, value, tint)
  if not value then return nil end
  return row { gap = 6, ring(value, { size = 16, color = value > 88 and "bad" or tint }), text(name, { size = 12, color = "dim" }) }
end

local function card(name, value, detail, history, tint)
  if not value then return nil end
  return column { pad = { 14, 12 }, gap = 8, radius = 20, fill = "fill",
    row { text(name, { weight = 600, color = "dim", grow = 1 }), text(value .. "%", { size = 15, weight = 600, tabular = true }) },
    graph(history, { color = tint, height = 38 }),
    detail and text(detail, { size = 12, color = "faint" }) or nil,
  }
end

return {
  view = function()
    return { gap = 12, gauge("CPU", cpu.percent, "accent"), gauge("GPU", gpu.percent, "violet"), gauge("RAM", memory.percent, "good") }
  end,

  panel = {
    width = 320,
    view = function()
      return {
        gap = 10,
        card("Processor", cpu.percent, nil, cpu.history, "accent"),
        card("Graphics", gpu.percent, nil, gpu.history, "violet"),
        card("Memory", memory.percent, format("%.1f of %.0f GB in use", memory.used_gb or 0, memory.total_gb or 0), memory.history, "good"),
        row { gap = 8, pad = { 6, 2 },
          icon("hard-drive", { size = 15, color = "dim" }),
          text(disk.free_gb and format("%d GB free on C:", disk.free_gb) or "", { color = "dim", grow = 1 }),
          row { gap = 4, pad = { 10, 5 }, radius = 13, hover = "hover", on_click = function() action.open "taskmgr.exe" end,
            text("Task Manager", { size = 12, color = "dim" }) } },
      }
    end,
  },
}

-- The coding agents at work. Lights up when one asks something or is done, until you have seen it.
local agents, clock = source.agents(), source.clock()

local LOOKS = {
  asks = { icon = "message-circle-question-mark", tint = "warn", say = "Waiting for you" },
  working = { icon = "sparkles", tint = "accent", say = "Working" },
  done = { icon = "check", tint = "good", say = "Finished" },
  failed = { icon = "circle-x", tint = "bad", say = "Ended with an error" },
  stopped = { icon = "square", tint = "dim", say = "Stopped" },
}

local function since(a)
  if a.since == 0 then return nil end
  local m = math.max(0, (clock.unix - a.since) // 60)
  local long = m < 1 and "a moment" or m < 60 and format("%d min", m) or m < 1440 and format("%d h %d min", m // 60, m % 60) or m < 2880 and "a day" or format("%d days", m // 1440)
  return a.state == "working" and "for " .. long or long .. " ago"
end

-- Titles may begin with a symbol that only terminal fonts have.
local function plain(title) return (title:gsub("\243[\176-\191][\128-\191][\128-\191]%s*", ""):gsub("\238[\128-\191][\128-\191]%s*", "")) end

local function agent(a)
  local look = LOOKS[a.state]
  local where = a.pane and a.folder or a.folder .. ", outside Tern"
  local detail = a.question ~= "" and a.question or look.say .. (since(a) and " " .. since(a) or "")
  return row { id = "agent " .. (a.pane or a.title), gap = 12, pad = { 12, 10 }, radius = 18, hover = a.pane and "hover", fill = (a.new or a.state == "asks") and "fill" or nil,
    on_click = a.pane and function() action.agent(a.pane) end,
    row { width = 36, height = 36, radius = 18, justify = "center", fill = "fill_strong", icon(look.icon, { size = 17, color = look.tint }) },
    column { gap = 2, grow = 1,
      text(a.title ~= "" and plain(a.title) or "New conversation", { weight = 600 }),
      text(detail, { size = 12, color = a.state == "asks" and "warn" or "dim" }),
      text(where, { size = 11, color = "faint" }) },
    a.pane and icon("chevron-right", { size = 15, color = "faint" }) or nil }
end

return {
  view = function()
    if (agents.asking or 0) > 0 then
      local more = agents.asking > 1 and agents.asking .. " agents need you" or "Agent needs you"
      local lit = agents.new
      return { gap = 7, pad = { 14, 0 }, radius = 17, fill = lit and "warn" or nil,
        icon("message-circle-question-mark", { size = 15, color = lit and "ink" or "warn" }), text(more, { weight = 600, color = lit and "ink" or "text" }) }
    end
    if (agents.failed or 0) > 0 then
      return { gap = 7, icon("circle-x", { size = 15, color = "bad" }), text(agents.failed > 1 and agents.failed .. " agents failed" or "Agent failed", { weight = 600 }) }
    end
    if (agents.finished or 0) > 0 then
      return { gap = 7, icon("circle-check", { size = 15, color = "good" }), text(agents.finished > 1 and agents.finished .. " agents done" or "Agent done", { weight = 600 }) }
    end
    if (agents.working or 0) > 0 then
      return { gap = 7, icon("sparkles", { size = 15, color = "accent" }), text(agents.working, { weight = 600, tabular = true }) }
    end
  end,

  panel = {
    width = 348,
    view = function(opened)
      if opened then action.agent() end
      local list = { gap = 4, pad = { 10, 14 },
        row { pad = { 12, 4 }, text("Agents", { size = 17, weight = 600, grow = 1 }),
          (agents.working or 0) > 0 and text(agents.working .. " working", { size = 12, color = "dim" }) or nil } }
      for i, a in ipairs(agents.list or {}) do
        if i > 8 then break end
        list[#list + 1] = agent(a)
      end
      if #list == 1 then
        list[2] = row { height = 64, justify = "center", text(agents.list and "No conversations are open" or "Looking", { size = 12, color = "faint" }) }
      end
      return list
    end,
  },
}

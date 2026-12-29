-- Tailscale and Cloudflare WARP, each only where it is installed. On the bar while one of them is on.
local network = source.network()
local tail = source.command { line = "tailscale status --json", every = 5 }
local warp = source.command { line = "warp-cli -j status", every = 5 }
local clock = source.clock { seconds = true } -- read only while something was just switched
local wanted = {} -- what was just switched, until the answer agrees or twenty seconds have gone by
local copied

local function on(name, really)
  local w = wanted[name]
  if w and w.last ~= clock.unix then w.n, w.last = w.n + 1, clock.unix end
  if w and (w.to == really or w.n > 20) then wanted[name], w = nil, nil end
  if w then return w.to end
  return really
end

local function flip(name, now, line)
  return function()
    wanted[name] = { to = not now, n = 0 }
    action.run(line)
  end
end

local function switch(now, act)
  return row { width = 44, height = 26, radius = 13, pad = { 3, 0 }, justify = now and "end" or "start", fill = now and "accent" or "fill_strong", hover = "hover",
    on_click = act, row { width = 20, height = 20, radius = 10, fill = "text" } }
end

local function service(t)
  return row { id = t.title, gap = 12, pad = { 14, 12 }, radius = 20, fill = "fill",
    row { width = 38, height = 38, radius = 19, justify = "center", fill = t.on and "accent" or "fill_strong", icon(t.icon, { size = 18, color = t.on and "ink" or "text" }) },
    column { gap = 1, grow = 1, text(t.title, { weight = 600 }), text(t.detail, { size = 12, color = "dim" }) },
    t.act and switch(t.on, t.act) or nil }
end

local KINDS = { android = "smartphone", iOS = "smartphone", windows = "monitor", linux = "laptop", macOS = "laptop" }

local function devices()
  local list, seen = {}, {}
  for _, d in pairs(tail.json.Peer or {}) do
    -- Devices that others share have no name of their own here.
    local name = (d.DNSName or ""):match "^[^.]+"
    -- Nor is this PC itself one, under an older entry.
    local own = tail.json.Self and d.HostName == tail.json.Self.HostName and not d.Online
    if name and not own and d.TailscaleIPs and (not seen[name] or d.Online) then seen[name] = { name = name, title = d.HostName, online = d.Online, os = d.OS, ip = d.TailscaleIPs[1] } end
  end
  for _, d in pairs(seen) do list[#list + 1] = d end
  table.sort(list, function(a, b) if a.online ~= b.online then return a.online end; return a.name < b.name end)
  return list
end

return {
  view = function()
    if not network.tailscale and not network.warp then return nil end
    return { gap = 10, network.tailscale and icon("waypoints", { size = 15, color = "good" }) or nil, network.warp and icon("shield-check", { size = 15, color = "accent" }) or nil }
  end,

  panel = {
    width = 348,
    view = function(opened)
      if opened then copied, wanted = nil, {} end
      local ready = tail.json and tail.json.BackendState
      local up = on("tailscale", ready == "Running")
      local safe = on("warp", warp.json and warp.json.status == "Connected" or false)
      local list = { gap = 8, row { pad = { 4, 4 }, text("Connections", { size = 17, weight = 600 }) },
        tail.ok ~= false and service { title = "Tailscale", icon = "waypoints", on = up,
          detail = ready == "NeedsLogin" and "Sign in first" or wanted.tailscale ~= nil and "One moment" or up and "On" or tail.ok and "Off" or "Looking",
          act = ready and flip("tailscale", up, up and "tailscale down" or "tailscale up") } or nil,
        warp.ok ~= false and service { title = "Cloudflare WARP", icon = "shield-check", on = safe,
          detail = wanted.warp ~= nil and "One moment" or safe and "On" or warp.ok and "Off" or "Looking",
          act = warp.json and flip("warp", safe, safe and "warp-cli disconnect" or "warp-cli connect") } or nil }
      if tail.ok == false and warp.ok == false then list[4] = row { height = 60, justify = "center", text("Neither Tailscale nor WARP is installed", { size = 12, color = "faint" }) } end
      if up and ready == "Running" then
        local rows = { gap = 2, id = "devices" }
        for i, d in ipairs(devices()) do
          if i > 6 then break end
          rows[#rows + 1] = row { id = "device " .. d.name, gap = 12, pad = { 14, 10 }, radius = 14, hover = "hover", on_click = function() copied = d.name; action.copy(d.ip) end,
            icon(KINDS[d.os] or "monitor", { size = 17, color = d.online and "good" or "faint" }),
            text(d.title, { grow = 1, color = d.online and "text" or "dim" }),
            text(copied == d.name and "Address copied" or d.online and "Online" or "Offline", { size = 12, color = copied == d.name and "good" or "dim" }) }
        end
        list[4] = column(rows)
        list[5] = row { justify = "center", text("Click a device to copy its address", { size = 11, color = "faint" }) }
      end
      return list
    end,
  },
}

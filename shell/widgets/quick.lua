-- Network, Bluetooth and sound, with the control centre behind them. Scroll for volume.
local audio, network, bluetooth, media = source.audio(), source.network(), source.bluetooth(), source.media()
local wifi, mixer, devices = source.wifi(), source.mixer(), source.bluetooth_devices()
local headset, notices = source.headset { every = 10 }, source.notices()
local page = "main"
local sure -- the power action that waits for a second click

local function speaker()
  if audio.muted or audio.volume == 0 then return "volume-x" end
  return (audio.volume or 0) < 50 and "volume-1" or "volume-2"
end

local function go(name)
  return function()
    page, sure = name, nil
    if name == "wifi" then action.wifi_scan() end
  end
end

local function round_button(name, act, t)
  t = t or {}
  return row { width = 34, height = 34, radius = 17, justify = "center", hover = "hover", fill = t.fill,
    on_click = act, icon(name, { size = t.size or 18, solid = t.solid, color = t.color }) }
end

-- A tile whose round icon switches and whose rest opens a page.
local function door(t)
  return row { grow = 1, gap = 11, pad = { 12, 12 }, radius = 20, fill = "fill", hover = "hover", on_click = t.open,
    row { width = 38, height = 38, radius = 19, justify = "center", fill = t.on and "accent" or "fill_strong", hover = "hover", on_click = t.switch or t.open,
      icon(t.icon, { size = 18, color = t.on and "ink" or "text" }) },
    column { gap = 1, grow = 1, text(t.title, { weight = 600 }), text(t.detail, { size = 12, color = "dim" }) },
  }
end

local function volume()
  local covered = not audio.muted and (audio.volume or 0) > 12
  return slider(audio.muted and 0 or audio.volume or 0, {
    id = "volume", from = audio.volume, height = 50, radius = 20, pad = { 17, 0 }, color = "text",
    on_change = function(v) if audio.muted then action.toggle_mute() end; action.set_volume(v) end,
    icon(speaker(), { size = 19, color = covered and "ink" or "text" }),
    text(audio.muted and "Muted" or (audio.volume or 0) .. "%", { grow = 1, justify = "end", weight = 600, tabular = true,
      color = not audio.muted and (audio.volume or 0) > 90 and "ink" or "text" }),
  })
end

local function playing()
  if not media.available then return nil end
  return row { id = "playing", pad = { 12, 12 }, gap = 12, radius = 20, fill = "fill",
    media.art and image(media.art, { size = 52, radius = 12 })
      or row { width = 52, height = 52, radius = 12, justify = "center", fill = "fill_strong", icon("disc-3", { size = 22, color = "violet" }) },
    column { gap = 2, grow = 1,
      text(media.title, { weight = 600 }),
      text(media.artist or "", { size = 12, color = "dim" }) },
    row { gap = 0, round_button(media.playing and "pause" or "play", function() action.media("toggle") end, { solid = true }),
      round_button("skip-forward", function() action.media("next") end, { solid = true }) },
  }
end

local function head(title, extra)
  return row { gap = 6, pad = { 2, 0 }, round_button("chevron-left", go "main", { color = "dim" }), text(title, { size = 17, weight = 600, grow = 1 }), extra }
end

-- One line of a list: icon, name, and what is on the right.
local function line(t)
  return row { id = t.id or t.name, gap = 12, pad = { 14, 10 }, radius = 14, hover = "hover", on_click = t.on_click, fill = t.on and "fill" or nil, glide = t.glide,
    icon(t.icon, { size = 17, color = t.on and "accent" or "dim" }), text(t.name, { grow = 1, weight = t.on and 600 or 500 }),
    t.detail and text(t.detail, { size = 12, color = "dim" }) or nil,
    t.mark and icon(t.mark, { size = 14, color = t.on and "accent" or "faint" }) or nil }
end

local function switch(on, act)
  return row { width = 44, height = 26, radius = 13, pad = { 3, 0 }, justify = on and "end" or "start", fill = on and "accent" or "fill_strong", hover = "hover",
    on_click = act, row { width = 20, height = 20, radius = 10, fill = "text" } }
end

local function note(words) return row { height = 44, justify = "center", text(words, { size = 12, color = "faint" }) } end
local function more(words, where) return row { height = 38, radius = 14, justify = "center", hover = "hover", on_click = function() action.open(where) end, text(words, { size = 12, color = "dim" }) } end

local pages = {}

function pages.main()
  local wired = network.kind == "ethernet"
  return {
    id = "main", gap = 10,
    grid { gap = 10,
      door { icon = wired and "ethernet-port" or network.online and "wifi" or "wifi-off", title = wired and "Network" or "Wi-Fi", on = network.online,
        detail = wired and "Wired" or wifi.name or network.online and "Connected" or "Offline", open = go "wifi" },
      door { icon = "bluetooth", title = "Bluetooth", on = bluetooth.on, detail = bluetooth.available == false and "Not available" or bluetooth.on and "On" or "Off",
        open = go "bluetooth", switch = function() action.bluetooth(not bluetooth.on) end },
      door { icon = audio.mic_muted and "mic-off" or "mic", title = "Microphone", detail = audio.mic_muted and "Muted" or "On", on = not audio.mic_muted,
        open = function() action.toggle_mic() end },
      door { icon = speaker(), title = "Sound", detail = audio.muted and "Muted" or headset.on and "Headset " .. headset.level .. "%" or "Outputs", on = not audio.muted, open = go "sound", switch = function() action.toggle_mute() end },
      door { icon = "waypoints", title = "Connections", on = network.tailscale or network.warp,
        detail = network.warp and (network.tailscale and "Tailscale, WARP" or "WARP") or network.tailscale and "Tailscale" or "Off", open = function() action.toggle("connections") end },
      door { icon = "camera", title = "Screenshots", detail = "Latest", open = function() action.toggle("screenshots") end,
        switch = function() action.toggle("snip") end },
    },
    volume(),
    playing(),
    row { gap = 8, pad = { 4, 0 },
      round_button("bell", function() action.toggle("notices") end, { size = 17, color = "dim" }),
      round_button(notices.quiet and "bell-off" or "bell-ring", function() action.notice("quiet") end, { size = 17, color = "dim" }),
      round_button("monitor", function() action.toggle("displays") end, { size = 17, color = "dim" }),
      round_button("settings", function() action.open "ms-settings:" end, { size = 17, color = "dim" }),
      round_button("palette", function() action.toggle("appearance") end, { size = 17, color = "dim" }),
      spacer(),
      round_button("lock", function() action.lock() end, { size = 17, color = "dim" }),
      round_button("power", go "power", { size = 17, color = "dim" }) },
  }
end

function pages.wifi()
  local list = { id = "wifi", depth = 1, gap = 4, head("Wi-Fi", wifi.available and switch(wifi.on, function() action.wifi(not wifi.on) end) or nil) }
  if network.kind == "ethernet" then list[#list + 1] = line { icon = "ethernet-port", name = network.name, on = true, detail = "Connected" } end
  if wifi.available == false then
    list[#list + 1] = note "No Wi-Fi adapter"
  elseif wifi.on == false then
    list[#list + 1] = note "Wi-Fi is off"
  else
    for i, n in ipairs(wifi.list or {}) do
      if i > 8 then break end
      list[#list + 1] = line { icon = n.signal > 66 and "wifi" or n.signal > 33 and "wifi-high" or "wifi-low", name = n.name, on = n.connected,
        detail = n.connected and "Connected" or n.known and "Saved" or nil, mark = n.connected and "check" or n.secure and "lock" or nil,
        on_click = function()
          if n.connected then action.wifi_leave()
          elseif n.known then action.wifi_join(n.name)
          -- Windows asks for the password itself.
          else action.open "ms-availablenetworks:" end
        end }
    end
    if #(wifi.list or {}) == 0 then list[#list + 1] = note "Looking for networks" end
  end
  list[#list + 1] = more("Network settings", "ms-settings:network")
  return list
end

function pages.bluetooth()
  local list = { id = "bluetooth", depth = 1, gap = 4, head("Bluetooth", bluetooth.available and switch(bluetooth.on, function() action.bluetooth(not bluetooth.on) end) or nil) }
  if not bluetooth.on then
    list[#list + 1] = note "Bluetooth is off"
  else
    for _, d in ipairs(devices.list or {}) do
      list[#list + 1] = line { icon = d.connected and "bluetooth-connected" or "bluetooth", name = d.name, on = d.connected, detail = d.connected and "Connected" or nil,
        on_click = function() action.open "ms-settings:bluetooth" end }
    end
    if #(devices.list or {}) == 0 then list[#list + 1] = note(devices.list and "No paired devices" or "Looking for devices") end
  end
  list[#list + 1] = more("Pair a device", "ms-settings:bluetooth")
  return list
end

function pages.sound()
  local list = { id = "sound", depth = 1, gap = 6, head "Sound", volume(), row { pad = { 14, 4 }, text("Output", { size = 12, weight = 600, color = "faint" }) } }
  for _, o in ipairs(mixer.outputs or {}) do
    list[#list + 1] = line { icon = o.name:lower():find "head" and "headphones" or "speaker", name = o.name, on = o.active, glide = o.active and "output" or nil,
      detail = headset.on and o.name:find "HyperX" and (headset.level .. "%" .. (headset.charging and ", charging" or "")) or nil, mark = o.active and "check" or nil,
      on_click = function() action.use_output(o.id) end }
  end
  if #(mixer.apps or {}) > 0 then list[#list + 1] = row { pad = { 14, 4 }, text("Apps", { size = 12, weight = 600, color = "faint" }) } end
  for _, a in ipairs(mixer.apps or {}) do
    list[#list + 1] = slider(a.volume, { id = "app " .. a.name, height = 40, radius = 16, pad = { 14, 0 }, color = "fill_strong",
      on_change = function(v) action.set_app_volume(a.id, v) end,
      text(a.name, { grow = 1 }), text(a.volume .. "%", { size = 12, color = "dim", tabular = true }) })
  end
  list[#list + 1] = more("Sound settings", "ms-settings:sound")
  return list
end

function pages.power()
  local function act(name, icon_name, what)
    local asked = sure == what
    return line { id = what, icon = icon_name, name = asked and "Click again to " .. name:lower() or name, on = asked,
      on_click = function()
        if asked or what == "sleep" then action.power(what) else sure = what end
      end }
  end
  return { id = "power", depth = 1, gap = 4, head "Power",
    line { icon = "lock", name = "Lock", on_click = function() action.lock() end },
    act("Sleep", "moon", "sleep"), act("Restart", "rotate-ccw", "restart"), act("Shut down", "power", "off"), act("Sign out", "log-out", "sign out") }
end

return {
  on_scroll = function(up) action.step_volume(up * 4) end,
  view = function()
    return {
      gap = 12,
      icon(network.kind == "ethernet" and "ethernet-port" or network.online == false and "wifi-off" or "wifi", { size = 15 }),
      icon(speaker(), { size = 16 }),
      -- The level, for a moment after it changed.
      audio.recent and text(audio.muted and "Muted" or audio.volume .. "%", { size = 12, weight = 600, tabular = true }) or nil,
      icon("sliders-horizontal", { size = 15 }),
    }
  end,

  panel = {
    width = 348,
    view = function(opened_on)
      if opened_on then go(opened_on ~= "" and opened_on or "main")() end
      return pages[page]()
    end,
  },
}

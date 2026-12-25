-- Register a Rex client for this desktop. The local manager can also be
-- the execution endpoint when a session on another host opens a pane here.
local dir = debug.getinfo(1, "S").source:gsub("\\", "/"):match("^@?(.+)/[^/]+$") or "."
local hosted = dofile(dir .. "/hosted.lua")
local input = dofile(dir .. "/keyboard.lua")
local stream = dofile(dir .. "/stream.lua")
local string_arg = {type = "string"}

return function(panes, options)
  local locator = panes.locator(options.owner)
  local function terminal(event)
    local pane = panes.detached(event.session_id, event.block_id)
    assert(pane.owner == event.args.owner, "Rex terminal owner changed")
    local pid = assert(hosted.child(rex, event.session_id, pane), "Rex terminal has no live child")
    return {owner = pane.owner, host_id = pane.host_id, child = pid}
  end

  local function prepare(event, deadline)
    local args = event.args
    assert(event.action == panes.request, "unknown input action")
    assert(#args.scope <= 96 and args.scope:match("^[a-zA-Z0-9._%-]+$"), "invalid scope")
    local keyboard = assert(options.keyboard(), "no local input desktop")
    local pane
    if args.hosted then
      local source = terminal(event)
      pane = options.resolve(source)
      local current = terminal(event)
      assert(current.host_id == pane.host_id and current.child == source.child,
             "hosted Rex terminal changed")
      assert(options.resolve(source, pane).ok, "hosted Rex pane changed")
      -- The hosted focus check runs on another server. Check the caller
      -- here, on the execution server that received the request.
      local live = rex.call("client.inspect", {client_id = event.requester.client_id})
      assert(live and live.client.connection_state == "connected", "Rex requester disconnected")
    else
      local app, clients
      pane, app, clients = panes.lookup(event.session_id, event.block_id)
      assert(options.owner and pane.owner == args.owner and app.info.label == keyboard.label,
             "unexpected direct Rex owner")
      assert(clients.live[event.requester.client_id], "Rex requester disconnected")
    end
    return input.encode(keyboard.pid, pane, args.scope, args.op, deadline), keyboard.label
  end

  local function reply(event, result, reason)
    local response = {call_id = event.call_id}
    if result then response.result = result
    else
      -- Do not forward Lua paths, tool stderr or upstream transport errors.
      response.error = {code = "refused", message = reason}
    end
    rex.call("client.reply", response)
  end

  assert(rex.call("client.keymap", {actions = {
    {name = locator, kind = "client", title = "Locate Input Desktop",
     args = {type = "object", additionalProperties = false, required = {"owner"},
             properties = {owner = string_arg}}},
    {name = panes.request, kind = "client", title = "Input Source",
     args = {type = "object", additionalProperties = false, required = {"owner", "scope", "op", "hosted"},
       properties = {
         owner = string_arg, scope = string_arg, hosted = {type = "boolean"},
         op = {type = "object", required = {"name"}, additionalProperties = false,
               properties = {name = string_arg, id = string_arg, a = string_arg, b = string_arg}}
       }}}
  }}))
  -- Rex serializes client.perform before delivery. Each editor command
  -- opens its own CLI connection, so observe its arrival on this desktop
  -- to count server-side waiting without comparing clocks across hosts.
  local submit, close = input.channel(options.tool, stream)
  local deadlines, active = {}, nil
  local function client_changed(_, event)
    local client = event.client
    if event.type == "client_left" then
      -- Rex only sends an ID on departure. Recheck apps if the connection
      -- was not a CLI we observed joining (including pre-existing apps).
      local id = event.client_id
      if active == id then close() end
      if not deadlines[id] then options.refresh() end
      deadlines[id] = nil
    elseif client.info and client.info.kind == "app" then
      options.refresh()
    elseif event.type == "client_joined" then
      deadlines[client.client_id] = rex.time.monotonic() + panes.timeout_ms / 1000
    end
  end
  for _, name in ipairs({"client_joined", "client_changed", "client_left"}) do
    rex.on(name, client_changed)
  end
  -- A killed CLI can remain registered for reconnect after Rex cancels its call.
  rex.on("client_performed", function(_, event)
    if active and event.action == panes.request and event.requester.client_id == active
       and event.outcome ~= "performed" then close() end
  end)
  rex.on("client_perform_requested", function(_, event)
    -- A new delivery while a previous frame is pending means that Rex
    -- stopped waiting for the previous reply. Never replay such a frame.
    if active then close() end
    if event.action == locator then
      local ok, match = pcall(options.locate, event.args.owner)
      return reply(event, ok and match, "Cannot locate the Rex desktop")
    end
    local id = event.requester.client_id
    local now, deadline = rex.time.monotonic(), deadlines[id]
    if not deadline or deadline <= now then return reply(event, nil, "Input request expired") end
    deadline = math.min(deadline, now + input.timeout)
    local verified, data, label = pcall(prepare, event, deadline)
    if not verified then
      return reply(event, nil, "Cannot verify the focused Rex pane and input desktop")
    end
    active = id
    submit(data, deadline, function(output)
      active = nil
      if not output and not rex.fs.exists(options.tool) then
        return reply(event, nil, "Input executable missing. Run rex-im-select integration status rex on the input desktop")
      end
      reply(event, output and {label = label, output = output},
            "Input operation failed on the desktop. Check foreground Rex and enabled input sources")
    end)
  end)
  assert(rex.call("client.set_label", {label = options.name}))
end

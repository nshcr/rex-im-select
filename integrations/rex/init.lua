local dir = debug.getinfo(1, "S").source:gsub("\\", "/"):match("^@?(.+)/[^/]+$") or "."
local panes = dofile(dir .. "/pane.lua")
local apply = dofile(dir .. "/keyboard.lua").apply
local windows = package.config:sub(1, 1) == "\\"
local details = {ascii_layout = "ASCII", non_ascii_layout = "Layout", input_method = "IME"}

local function actions(tool)
  local function run(ctx, op)
    local pane, owner = panes.lookup(ctx.session_id, ctx.block_id)
    -- rex.call follows the session. rex.client stays on the input desktop.
    local client = ctx.server and assert(rex.client.inspect {client_id = ctx.client_id}).client or owner
    assert(client.client_id == ctx.client_id and client.info.kind == "app" and
           client.info.label == owner.info.label, "another app owns this pane")
    local peer = client.principal
    assert(peer.transport == (windows and "named_pipe" or "unix") and peer.pid, "run this action from the local Rex app")
    return apply(tool, peer.pid, pane, "default", op)
  end

  rex.action {
    name = "input_source_choose", title = "Choose Input Source", category = "Input Source",
    args = {id = "string?"},
    run = function(ctx, args)
      local id = args.id
      if not id then
        local sources = assert(rex.json.decode(run(ctx, {name = "list"}))).sources
        local items = {}
        for i, s in ipairs(sources) do
          items[i] = {id = s.id, title = s.name, subtitle = s.id, detail = details[s.kind]}
        end
        local reason
        id, reason = rex.ui.pick {title = "Choose Input Source", items = items}
        if reason == "cancelled" then return end
        assert(id, reason)
      end
      -- Re-resolve after the picker. Focus or ownership may have changed.
      run(ctx, {name = "set", id = id})
    end
  }
  rex.action {
    name = "input_source_ascii", title = "Use Direct Input", category = "Input Source",
    run = function(ctx) run(ctx, {name = "ascii"}) end
  }
  rex.action {
    name = "input_source_normal", title = "Enter Normal Mode", category = "Input Source",
    args = {id = "string?"},
    run = function(ctx, args) run(ctx, {name = "normal", id = args.id}) end
  }
  rex.action {
    name = "input_source_insert", title = "Restore Input Source", category = "Input Source",
    run = function(ctx) run(ctx, {name = "insert"}) end
  }
end

local states = {
  waiting = "Waiting", connecting = "Connecting", ready = "Ready",
  retrying = "Retrying", stopped = "Stopped"
}

local function describe(link)
  if link.error then return link.error end
  if link.conflict then return "Multiple apps use this device label on the host" end
  if link.state == "waiting" then return "Waiting for a single local Rex app" end
  if link.state == "connecting" then return "Registering the input receiver" end
  if link.state == "retrying" then return "Waiting to reconnect" end
  if link.state == "ready" then
    return link.app and "Receiver registered · App connected" or "Receiver registered"
  end
  return "Reload the Rex configuration to restart the manager"
end

local function show_status(status)
  if not status.tool_available then
    rex.ui.pick {title = "Input Plugin Status", items = {{
      id = "close", title = "Input executable missing",
      subtitle = "Run rex-im-select integration status rex on the input desktop", detail = "Close"
    }}}
    return
  end
  local items = {}
  for i, link in ipairs(status.hosts) do
    items[i] = {id = tostring(i), title = link.host, subtitle = describe(link),
                detail = states[link.state]}
  end
  if #items == 0 then
    items[1] = {id = "close", title = "Local only", subtitle = "No remote hosts configured", detail = "Close"}
  end
  local id = rex.ui.pick {
    title = "Input Plugin Status" .. (status.device and " · " .. status.device or ""), items = items
  }
  local index = tonumber(id)
  local link = index and status.hosts[index]
  if not link then return end

  local rows = {{id = "state", title = states[link.state], subtitle = describe(link)}}
  local function row(key, title, value)
    if value then table.insert(rows, {id = key, title = title, subtitle = tostring(value)}) end
  end
  if link.retry_at then row("retry", "Next retry", os.date("%X", link.retry_at)) end
  row("device", "Input device", status.device)
  row("version", "Rex Server", link.version)
  row("revision", "API revision", link.api_revision)
  row("host", "Host ID", link.host_id)
  row("app", "App connection", link.app)
  rex.ui.pick {title = link.host .. " · Input Source", items = rows}
end

return function(opts)
  -- The installer resolves executable paths and writes the host list once.
  assert(opts and opts.tool and opts.rex and opts.hosts, "run rex-im-select integration install rex")
  local tool, bin, hosts = opts.tool, opts.rex, opts.hosts
  for _, host in ipairs(hosts) do
    assert(type(host) == "string" and host:match("%S") and not host:match("^%-"), "invalid Rex host")
  end
  actions(tool)

  -- Status must also work from the manager's generation check. Read the
  -- latest pushed report without making a synchronous call back to it.
  local manager, err, latest
  if #hosts > 0 then
    local stream = dofile(dir .. "/stream.lua")
    -- Only an activated configuration owns a manager. Validation and failed
    -- reloads must never launch a second receiver for the same desktop.
    rex.after(0, function()
      manager, err = rex.exec.start({
        bin, "--autostart=false", "do", "--all", dir .. "/manager.lua", "--args", assert(rex.json.encode(opts))
      }, {
        env = {REX_BLOCK = false, REX_CLIENT = false, SSH_ASKPASS_REQUIRE = "never"},
        detach = true, stdout = stream.lines(function(report) latest = report end), stderr = false
      })
    end)
  end
  rex.action {
    name = panes.status, title = "Input Plugin Status", category = "Input Source",
    run = function(ctx)
      local running = manager and manager:running() or false
      local status = {running = running, pid = manager and manager.pid, error = err, hosts = rex.json.array({}),
                      config_id = opts.config_id, tool_available = rex.fs.exists(tool)}
      if running and latest then
        status.hosts, status.device = latest.hosts, latest.device
      else
        for i, host in ipairs(hosts) do
          status.hosts[i] = {host = host, state = running and "waiting" or "stopped", error = err}
        end
      end
      if ctx.origin == "palette" or ctx.origin == "key" then show_status(status) end
      return status
    end
  }
end

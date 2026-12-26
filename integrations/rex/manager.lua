-- Runs on the input desktop. Each link owns exactly one trusted Rex
-- connection. Its stdout also tells us which app ID that server assigned.
local dir = debug.getinfo(1, "S").source:gsub("\\", "/"):match("^@?(.+)/[^/]+$") or "."
local panes = dofile(dir .. "/pane.lua")
local hosted = dofile(dir .. "/hosted.lua")
local stream = dofile(dir .. "/stream.lua")
local register = dofile(dir .. "/client.lua")
local cfg = rex.args
local me = assert(rex.call("server.whoami", {})).principal
-- Allow three heartbeat intervals for a slow initial SSH handshake or a
-- silent receiver. Editor operations have a separate, shorter deadline.
local receiver_timeout = 3 * stream.heartbeat
local keyboard, waiting, retry
local links, checked = {}, {}

local function report()
  local hosts = {}
  for i, host in ipairs(cfg.hosts) do
    local link = links[host]
    hosts[i] = link and link.status or {host = host, state = "waiting", error = waiting}
  end
  stream.send({device = keyboard and keyboard.label, hosts = hosts})
end

local function stop(link)
  if link.child and link.child:running() then
    link.child:close_stdin()
    -- Give Rex a chance to unregister. A suspended child cannot handle SIGTERM.
    link.child:kill()
    if not link.child:wait(0.1) and link.child:running() then link.child:kill("SIGKILL") end
  end
end

local function disconnect()
  for _, link in pairs(links) do stop(link) end
  links, keyboard = {}, nil
end

-- A forwarded owner belongs to the session server. Resolve only IDs learned
-- through our own app or a registered receiver. A request cannot name a host.
local function session_host(owner)
  if not keyboard then return end
  if owner == keyboard.id then return rex end
  local name
  for host, link in pairs(links) do
    if link.status.app == owner and link.child:running() then
      assert(not name, "ambiguous Rex session host")
      name = host
    end
  end
  return name
end

local function locate(owner)
  return {label = session_host(owner) and keyboard.label or nil}
end

local function resolve(terminal, pane)
  local target = assert(session_host(terminal.owner), "unknown Rex session owner")
  local server = rex
  if target ~= rex then
    server = rex.server(target)
    -- rex.server opens a separate control stream. Observe layouts without
    -- joining sessions or claiming blocks on behalf of the desktop.
    assert(server.call("session.attach_all", {event_scope = "session"}))
  end
  if pane then return hosted.confirm(panes, server, keyboard.label, terminal, pane) end
  return hosted.visible(panes, server, keyboard.label, terminal)
end

-- Replies go only to the requesting child. Discard late callbacks from a
-- previous app, child process or configuration generation.
local function receive(host, link, msg)
  if links[host] ~= link or link.status.retry_at then return end
  link.seen = rex.time.monotonic()
  if msg.kind == "ping" then return end
  if msg.kind == "ready" then
    link.status = {host = host, state = "ready", app = msg.app, conflict = msg.conflict, host_id = msg.host_id,
                   version = msg.version, api_revision = msg.api_revision}
    report()
    return
  end
  local ok, result
  if msg.kind == "locate" then ok, result = pcall(locate, msg.owner)
  elseif msg.kind == "resolve" then ok, result = pcall(resolve, msg.terminal, msg.pane) end
  -- A session host's transport error can contain private paths or a login
  -- URL. The terminal host only needs to know that verification failed.
  if not ok then result = {error = "Cannot verify the focused pane on the Rex session host"} end
  if not link.child:write(assert(rex.json.encode(result)) .. "\n") then link.child:kill() end
end

local function start(host)
  local link = {status = {host = host, state = "connecting"}, seen = rex.time.monotonic()}
  links[host] = link
  local input = {label = keyboard.label, owner = keyboard.id, pid = keyboard.pid, tool = cfg.tool}
  link.child, link.error = rex.exec.start({
    cfg.rex, "--autostart=false", "--timeout", receiver_timeout .. "s", "-S", host,
    "do", "--all", dir .. "/receiver.lua", "--args", assert(rex.json.encode(input))
  }, {
    env = {REX_BLOCK = false, REX_CLIENT = false, SSH_ASKPASS_REQUIRE = "never"},
    detach = true, stdin = true,
    stdout = stream.lines(function(msg) receive(host, link, msg) end),
    stderr = function(chunk)
      -- Do not forward arbitrary server output, sign-in links or credentials.
      if chunk:find("could not be reached", 1, true) then link.error = "Host unreachable"
      elseif chunk:find("no host named", 1, true) then link.error = "Unknown Rex host"
      elseif chunk:find("Error:", 1, true) then link.error = "Rex connection failed" end
    end
  })
end

local function connect()
  if not keyboard then return end
  local changed, now = false, os.time()
  for _, host in ipairs(cfg.hosts) do
    local link = links[host]
    if not link or (link.status.retry_at and now >= link.status.retry_at) then
      start(host)
      changed = true
    elseif not link.status.retry_at then
      -- A stalled receiver can still have a live PID. Reuse its pipe traffic
      -- and the normal retry path without polling the server or keyboard.
      local stalled = rex.time.monotonic() - link.seen >= receiver_timeout
      if stalled or not link.child or not link.child:running() then
        link.status = {host = host, state = "retrying", retry_at = now + 10,
                       error = link.error or (stalled and "Receiver unresponsive" or "Receiver disconnected")}
        stop(link)
        changed = true
      end
    end
  end
  if changed then report() end
end

-- Local peers include proxies. Cache successful process checks per connection,
-- never a transient failure. An uncertain identity must retire old receivers.
local function discover()
  local clients = rex.call("client.list", {kinds = {"app"}})
  if not clients then return nil, "Cannot list local Rex clients", true end
  local devices, seen = {}, {}
  for _, c in ipairs(clients.clients or {}) do
    local p, info = c.principal, c.info
    if c.connection_state == "connected" and info and info.kind == "app" and
       info.label and info.label:match("%S") and panes.same_account(p, me) and
       p.pid and p.pid > 0 then
      local id = c.client_id
      local valid = checked[id]
      if valid == nil then
        local r = rex.exec({cfg.tool, "is-rex", tostring(p.pid)}, {timeout = 1})
        if not r or not r.ok then return nil, "Cannot verify the local Rex app", true end
        valid = r.stdout:match("^true%s*$") ~= nil
      end
      seen[id] = valid
      if valid then table.insert(devices, {id = id, label = info.label, pid = p.pid}) end
    end
  end
  checked = seen
  if #devices == 1 then return devices[1] end
  if #devices > 1 then return nil, "Multiple local Rex apps connected" end
end

local function refresh()
  local app
  app, waiting, retry = discover()
  if (app and app.label) ~= (keyboard and keyboard.label) then
    -- A terminal may run on this desktop. Give it the same discovery and
    -- duplicate-label rules as a terminal on any other server.
    assert(rex.call("client.set_label", {label = app and panes.receiver(app.label) or panes.desktop}))
  end
  if keyboard and (not app or app.id ~= keyboard.id or app.label ~= keyboard.label) then disconnect() end
  keyboard = app
  if app then connect() else report() end
end

local function current()
  for attempt = 1, 3 do
    local ok, status = pcall(rex.invoke, panes.status, {})
    if ok and status then
      if status.pid == me.pid then return true end
      break
    end
    if attempt < 3 then rex.sleep(0.1) end
  end
  disconnect()
  rex.stop()
  return false
end

rex.on("keymap_changed", current)
rex.every(2, function() if retry then refresh() else connect() end end)
register(panes, {
  name = panes.desktop, tool = cfg.tool, keyboard = function() return keyboard end,
  refresh = refresh, locate = locate, resolve = resolve
})
if current() then refresh() end

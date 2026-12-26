-- One rex -S HOST do connection per trusted host, running on the input
-- desktop. The only path back to the manager is its private process pipes.
local dir = debug.getinfo(1, "S").source:gsub("\\", "/"):match("^@?(.+)/[^/]+$") or "."
local panes = dofile(dir .. "/pane.lua")
local stream = dofile(dir .. "/stream.lua")
local register = dofile(dir .. "/client.lua")
local keyboard = rex.args
local host = assert(rex.call("server.status", {}))
local version = assert(rex.call("server.version", {}))

local function announce()
  local owner = panes.clients(rex, {"app"}).apps[keyboard.label]
  stream.send({kind = "ready", host_id = host.host_id, version = version.rex_version,
               api_revision = host.api_revision, app = owner or nil, conflict = owner == false})
  return owner
end

local function connected()
  stream.send({kind = "ping"})
  return keyboard
end

rex.every(stream.heartbeat, connected)
register(panes, {
  name = panes.receiver(keyboard.label), owner = assert(keyboard.owner), tool = keyboard.tool,
  keyboard = connected, refresh = announce,
  locate = function(owner) return stream.request({kind = "locate", owner = owner}) end,
  resolve = function(terminal, pane)
    assert(terminal.host_id == host.host_id, "unexpected execution host")
    return stream.request({kind = "resolve", terminal = terminal, pane = pane})
  end
})
announce()

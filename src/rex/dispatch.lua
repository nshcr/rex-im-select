-- Use one Rex connection for lookup and delivery. The editor never decides
-- which desktop process, executable, server address or restore key to use.
local q, sid, block = rex.args, rex.session_id, rex.block_id
assert(block == q.block and sid, "unexpected Rex target")
local pane, app, clients = panes.lookup(sid, block, true)
local receivers = clients.receivers
local label = app and app.info.label

if app and q.pid then
  local peer = app.principal
  if peer and peer.transport == q.transport and peer.pid == q.pid then
    local me = assert(rex.call("server.whoami", {})).principal
    if panes.same_account(peer, me) then
      return {route = "local", caller = me.pid, label = label, host = pane.host_id}
    end
  end
end

local function perform(id, action, args, timeout)
  local reply = assert(rex.call("client.perform", {
    client_id = id, session_id = sid, block_id = block, timeout_ms = timeout,
    action = action, args = args
  }))
  assert(reply.performed_by == id, "unexpected Rex receiver")
  return reply.result
end

-- For -H the owning app's connection exists only on the session server.
-- A desktop advertises its local owner in its Rex keymap. If the session
-- is elsewhere, a read-only query can match the ID on a trusted link.
local function receiver_for_pane()
  if app then
    local id = receivers[panes.receiver(label)]
    assert(id ~= false, "multiple input plugins for this owner")
    return assert(id, "no input plugin for this owner; check your input desktop's Rex configuration")
  end

  local owner, candidates, receiver = panes.locator(pane.owner), {}, nil
  local function select(id)
    assert(not receiver, "multiple input plugins for this owner")
    receiver = id
  end
  for _, id in pairs(receivers) do
    if id then
      local info = rex.call("client.inspect", {client_id = id})
      for _, action in ipairs(info and info.actions or {}) do
        local key = action.name
        if key == owner then
          select(id)
        elseif key == panes.locate or key:sub(1, #panes.locate + 1) == panes.locate .. "." then
          candidates[id] = key
        end
      end
    end
  end
  if receiver then return receiver end
  for id, key in pairs(candidates) do
    local ok, found = pcall(perform, id, key, {owner = pane.owner}, 300)
    local device = ok and type(found) == "table" and found.label
    if type(device) == "string" and receivers[panes.receiver(device)] == id then
      select(id)
    end
  end
  return assert(receiver, "no unique input plugin for this hosted pane; check the trusted session and terminal hosts")
end

local receiver = receiver_for_pane()
local result = perform(receiver, panes.request, {
  owner = pane.owner, scope = q.scope, op = q.op, hosted = not app
}, panes.timeout_ms)
assert((not label or label == result.label) and receivers[panes.receiver(result.label)] == receiver,
       "unexpected Rex receiver label")
return {route = app and "remote" or "hosted", label = result.label, output = result.output}

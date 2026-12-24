-- Shared by the editor CLI and the desktop plugin. A session owns the
-- visible layout. A -H terminal also has a detached block on its own server.
local desktop = "rex-im-select"
local M = {
  prefix = desktop .. "/",
  desktop = desktop,
  status = "input_source_status",
  request = "input_source.request",
  timeout_ms = 1500,
  locate = "input_source.locate",
  terminal = "com.superlogical.terminal",
}

-- A silent duplicate is still a conflict. Count all live registrations
-- before any discovery request. Never let response order break a tie.
local function record(index, name, id)
  if index[name] == nil then index[name] = id else index[name] = false end
end

function M.clients(server, kinds)
  local clients = {live = {}, apps = {}, receivers = {}}
  for _, c in ipairs(assert(server.call("client.list", {kinds = kinds})).clients or {}) do
    if c.connection_state == "connected" then
      clients.live[c.client_id] = c
      local name = c.info and c.info.label
      if name and c.info.kind == "app" then
        record(clients.apps, name, c.client_id)
      elseif name and c.info.kind == "cli" and name:sub(1, #M.prefix) == M.prefix then
        record(clients.receivers, name, c.client_id)
      end
    end
  end
  return clients
end

function M.active(server, sid)
  local view = assert(server.call("session.view", {session_id = sid}))
  for _, window in ipairs(view.windows or {}) do
    if window.window_id == view.active_window_id then
      for _, layer in ipairs(window.layers or {}) do
        for _, pane in ipairs(layer.blocks or {}) do
          if pane.block_id == window.focused_block_id then return pane end
        end
      end
    end
  end
end

local function available(pane)
  if pane.availability then
    error("Rex pane unavailable: " .. (pane.availability.reason or pane.availability.state or "unknown"), 0)
  end
  assert(pane.owner and pane.host_id, "Rex pane has no owner or host")
  return pane
end

function M.detached(sid, block)
  local list = assert(rex.call("session.list_blocks", {session_id = sid}))
  for _, p in ipairs(list.blocks or {}) do
    if p.block_id == block and p.placement == "detached" and not p.host
       and p.creator_name == M.terminal then
      return available(p)
    end
  end
  error("Rex pane is not focused", 0)
end

-- Match the full live app identity. The label is only for discovery.
function M.session_app(clients, sid, owner)
  local app = clients.live[owner]
  assert(app and app.info and app.info.kind == "app", "no connected app owns this pane")
  local name = app.info.label
  assert(name and name:match("%S") and not name:match("%c"), "invalid Rex app label")
  assert(clients.apps[name] == owner, "ambiguous Rex app label")
  for _, id in ipairs(app.session_ids or {}) do
    if id == sid then return app end
  end
  error("Rex app left the session", 0)
end

function M.lookup(sid, block, allow_detached)
  local pane = M.active(rex, sid)
  -- session.view can yield inside pcall. Sample app labels and live
  -- requesters together afterwards, even if their events are still queued.
  local clients = M.clients(rex)
  if not pane or pane.block_id ~= block then
    if allow_detached then
      local detached = M.detached(sid, block)
      assert(not clients.live[detached.owner], "Rex pane is not focused")
      return detached, nil, clients
    end
    error("Rex pane is not focused", 0)
  end
  available(pane)
  return pane, M.session_app(clients, sid, pane.owner), clients
end

-- Advertise the local session owner's ID through the native action list.
-- A session on a third machine has its own IDs and uses the read-only probe.
function M.locator(owner)
  if not owner then return M.locate end
  return M.locate .. "." .. owner:gsub("^client:", "owner_"):gsub("-", "")
end

-- Rex labels are limited to 64 bytes. A short key is enough for discovery.
function M.receiver(label)
  if #M.prefix + #label <= 64 then return M.prefix .. label end
  local hash = 5381
  for i = 1, #label do hash = (hash * 33 + label:byte(i)) % 4294967296 end
  return M.prefix .. string.format("%08x", hash)
end

function M.same_account(peer, me)
  if not peer or not me or peer.transport ~= me.transport then return false end
  if peer.transport == "unix" then
    return type(me.uid) == "number" and me.uid == peer.uid
  end
  return peer.transport == "named_pipe" and type(me.sid) == "string" and
         me.sid ~= "" and me.sid == peer.sid
end

return M

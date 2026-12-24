-- A -H terminal has two IDs. Only its session server can see which of the
-- displayed panes has focus. Only its execution server knows REX_BLOCK.
local function child(server, sid, pane)
  local process = assert(server.call("com.superlogical.terminal.process", {
    session_id = sid, block_id = pane.block_id, args = {}
  }))
  local pid = process.child and process.child.pid
  if type(pid) == "number" and pid > 0 then return pid end
end

local function matches(panes, pane, terminal)
  return pane and pane.host and pane.creator_name == panes.terminal and
         pane.owner == terminal.owner and pane.host_id == terminal.host_id and
         not pane.availability
end

-- The two ends describe the same live child, not the editor in the foreground.
-- Never use a PID alone to route, authorize or remember an input source.
local function visible(panes, server, label, terminal)
  local clients = panes.clients(server, {"app"})
  assert(clients.apps[label] == terminal.owner, "Rex session owner changed")
  local found, session
  for _, sid in ipairs(clients.live[terminal.owner].session_ids or {}) do
    local pane = panes.active(server, sid)
    if matches(panes, pane, terminal) and child(server, sid, pane) == terminal.child then
      assert(not found, "ambiguous hosted Rex pane")
      found, session = pane, sid
    end
  end
  assert(found, "hosted Rex pane is not focused or unavailable")
  return {block_id = found.block_id, host_id = found.host_id, session_id = session}
end

local function confirm(panes, server, label, terminal, pane)
  local latest = panes.active(server, pane.session_id)
  assert(matches(panes, latest, terminal) and latest.block_id == pane.block_id,
         "hosted Rex pane changed during lookup")
  -- A rename leaves the owner ID intact. The manager may still be in the
  -- same callback that did the initial lookup, unable to process the change.
  local clients = panes.clients(server, {"app"})
  local app = panes.session_app(clients, pane.session_id, latest.owner)
  assert(app.info.label == label, "hosted Rex app changed during lookup")
  return {ok = true}
end

return {child = child, visible = visible, confirm = confirm}

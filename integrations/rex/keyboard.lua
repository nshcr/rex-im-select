local timeout, commit_margin = 1.2, 0.2

-- Leave time for the OS switch, snapshot write and reply after validation.
local function budget(deadline)
  local remaining = deadline - rex.time.monotonic() - commit_margin
  assert(remaining > 0, "Input request expired")
  return remaining
end

-- Only the input desktop chooses the executable and the app PID. Keep the
-- result as JSON so Lua cannot turn an empty array into an object or drop null.
local function encode(pid, pane, scope, op, deadline, confirm)
  -- Rex's monotonic clock is process-local. Only the keyboard worker on
  -- this same machine needs a wall-clock timestamp for the remaining time.
  local remaining = deadline and budget(deadline)
  local input = assert(rex.json.encode({
    pane = {pid = pid, host = pane.host_id, block = pane.block_id},
    deadline_ms = remaining and math.floor((rex.time.now() + remaining) * 1000),
    scope = scope, op = op, confirm = confirm and true
  }))
  assert(#input <= 16384, "oversized input source request")
  return input
end

local function apply(tool, pid, pane, scope, op)
  local input = encode(pid, pane, scope, op)
  -- A picker or remote pane lookup may have spent most of the action's budget.
  local remaining = rex.time_left()
  assert(remaining > 0, "Input action expired")
  local result = assert(rex.exec({tool, "apply"}, {stdin = input, timeout = math.min(timeout, remaining)}))
  if not result.ok then
    error(result.stderr ~= "" and result.stderr or "Desktop input operation failed", 0)
  end
  return result.stdout
end

-- Mode changes often arrive in bursts. Reuse OS initialization while the
-- editor is active, then close stdin. The child never listens on a socket.
local function channel(tool, stream)
  local process, timer, pending

  local function close()
    local child, reply = process, pending and pending.reply
    if timer then timer:cancel() end
    process, pending, timer = nil, nil, nil
    if child and child:running() then
      child:close_stdin()
      if reply then
        -- EOF revokes an uncommitted frame. Let an accepted OS switch finish
        -- publishing its snapshot before retiring an unresponsive worker.
        rex.after(1, function()
          if child:running() then child:kill("SIGKILL") end
        end)
      end
    end
    if reply then reply(nil) end -- Never replay a timed-out operation.
  end

  local function submit(input, deadline, confirm, reply)
    assert(not pending, "input operation already in progress")
    if timer then timer:cancel() end
    if not process or not process:running() then
      local child
      child = rex.exec.start({tool, "apply", "--stream"}, {
        stdin = true, detach = true, stderr = false,
        stdout = stream.lines(function(message)
          if process ~= child or not pending then return end
          if message.confirm then
            local request = pending
            local ok = request.confirm and pcall(request.confirm)
            -- The lookup may yield while this request times out or is revoked.
            if pending ~= request then return end
            if not ok or not child:write("true\n") then return close() end
            request.confirm = nil
            return
          end
          if pending.confirm then return close() end
          local done = pending.reply
          pending = nil
          timer:cancel()
          timer = rex.after(15, close)
          done(message.output)
        end)
      })
      process = child
    end
    pending = {reply = reply, confirm = confirm}
    local remaining = deadline - rex.time.monotonic()
    if not process or remaining <= 0 then return close() end
    timer = rex.after(remaining, close)
    if not process:write(input .. "\n") then close() end
  end
  return submit, close
end

return {apply = apply, encode = encode, channel = channel, timeout = timeout, budget = budget}

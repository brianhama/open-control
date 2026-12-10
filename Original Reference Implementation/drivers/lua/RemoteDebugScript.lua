print("RemoteDebugScript.lua executing")
s_start, s_end = string.find(hostAndPort, ":")
host = string.sub(hostAndPort, 0, s_start-1)
port = string.sub(hostAndPort, s_end+1, -1)

-----------------------------------------------------------------------------
-- LuaSocket helper module
-- Author: Diego Nehab
-- RCS ID: $Id: socket.lua,v 1.22 2005/11/22 08:33:29 diego Exp $
-----------------------------------------------------------------------------

-----------------------------------------------------------------------------
-- Declare module and import dependencies
-----------------------------------------------------------------------------
local base = _G
--local string = require("string")
--local math = require("math")
--local socket = require("socket.core")
--module("socket")

-----------------------------------------------------------------------------
-- Exported auxiliar functions
-----------------------------------------------------------------------------
function connect(address, port, laddress, lport)
    local sock, err = socket.tcp()
    if not sock then return nil, err end
    if laddress then
        local res, err = sock:bind(laddress, lport, -1)
        if not res then return nil, err end
    end
    local res, err = sock:connect(address, port)
    if not res then return nil, err end
    return sock
end

function bind(host, port, backlog)
    local sock, err = socket.tcp()
    if not sock then return nil, err end
    sock:setoption("reuseaddr", true)
    local res, err = sock:bind(host, port)
    if not res then return nil, err end
    res, err = sock:listen(backlog)
    if not res then return nil, err end
    return sock
end

--try = newtry()

function choose(table)
    return function(name, opt1, opt2)
        if base.type(name) ~= "string" then
            name, opt1, opt2 = "default", name, opt1
        end
        local f = table[name or "nil"]
        if not f then base.error("unknown key (".. base.tostring(name) ..")", 3)
        else return f(opt1, opt2) end
    end
end

-----------------------------------------------------------------------------
-- Socket sources and sinks, conforming to LTN12
-----------------------------------------------------------------------------
-- create namespaces inside LuaSocket namespace
sourcet = {}
sinkt = {}

BLOCKSIZE = 2048

sinkt["close-when-done"] = function(sock)
    return base.setmetatable({
        getfd = function() return sock:getfd() end,
        dirty = function() return sock:dirty() end
    }, {
        __call = function(self, chunk, err)
            if not chunk then
                sock:close()
                return 1
            else return sock:send(chunk) end
        end
    })
end

sinkt["keep-open"] = function(sock)
    return base.setmetatable({
        getfd = function() return sock:getfd() end,
        dirty = function() return sock:dirty() end
    }, {
        __call = function(self, chunk, err)
            if chunk then return sock:send(chunk)
            else return 1 end
        end
    })
end

sinkt["default"] = sinkt["keep-open"]

sink = choose(sinkt)

sourcet["by-length"] = function(sock, length)
    return base.setmetatable({
        getfd = function() return sock:getfd() end,
        dirty = function() return sock:dirty() end
    }, {
        __call = function()
            if length <= 0 then return nil end
            local size = math.min(socket.BLOCKSIZE, length)
            local chunk, err = sock:receive(size)
            if err then return nil, err end
            length = length - string.len(chunk)
            return chunk
        end
    })
end

sourcet["until-closed"] = function(sock)
    local done
    return base.setmetatable({
        getfd = function() return sock:getfd() end,
        dirty = function() return sock:dirty() end
    }, {
        __call = function()
            if done then return nil end
            local chunk, err, partial = sock:receive(socket.BLOCKSIZE)
            if not err then return chunk
            elseif err == "closed" then
                sock:close()
                done = 1
                return partial
            else return nil, err end
        end
    })
end


sourcet["default"] = sourcet["until-closed"]

source = choose(sourcet)

------------------ End of socket code ---------------------------
------------------ Start of table saving stuff ------------------
--[[
   Save Table to File/Stringtable
   Load Table from File/Stringtable
   v 0.94

   Lua 5.1 compatible

   Userdata and indices of these are not saved
   Functions are saved via string.dump, so make sure it has no upvalues
   References are saved
   ----------------------------------------------------
   table.save( table [, filename] )

   Saves a table so it can be called via the table.load function again
   table must a object of type 'table'
   filename is optional, and may be a string representing a filename or true/1

   table.save( table )
      on success: returns a string representing the table (stringtable)
      (uses a string as buffer, ideal for smaller tables)
   table.save( table, true or 1 )
      on success: returns a string representing the table (stringtable)
      (uses io.tmpfile() as buffer, ideal for bigger tables)
   table.save( table, "filename" )
      on success: returns 1
      (saves the table to file "filename")
   on failure: returns as second argument an error msg
   ----------------------------------------------------
   table.load( filename or stringtable )

   Loads a table that has been saved via the table.save function

   on success: returns a previously saved table
   on failure: returns as second argument an error msg
   ----------------------------------------------------

   chillcode, http://lua-users.org/wiki/SaveTableToFile
   Licensed under the same terms as Lua itself.
]]--
do
   -- declare local variables
   --// exportstring( string )
   --// returns a "Lua" portable version of the string
   local function exportstring( s )
      s = string.format( "%q",s )
      -- to replace
      s = string.gsub( s,"\\\n","\\n" )
      s = string.gsub( s,"\r","\\r" )
      s = string.gsub( s,string.char(26),"\"..string.char(26)..\"" )
      return s
   end
--// The Save Function
function table.save(  tbl,filename )
   local charS,charE = "   ","\n"
   local file,err
   -- create a pseudo file that writes to a string and return the string
   if not filename then
      file =  { write = function( self,newstr ) self.str = self.str..newstr end, str = "" }
      charS,charE = "",""
   -- write table to tmpfile
   elseif filename == true or filename == 1 then
      charS,charE,file = "","",io.tmpfile()
   -- write table to file
   -- use io.open here rather than io.output, since in windows when clicking on a file opened with io.output will create an error
   else
      file,err = io.open( filename, "w" )
      if err then return _,err end
   end
   -- initiate variables for save procedure
   local tables,lookup = { tbl },{ [tbl] = 1 }
   file:write( "return {"..charE )
   for idx,t in ipairs( tables ) do
      if filename and filename ~= true and filename ~= 1 then
         file:write( "-- Table: {"..idx.."}"..charE )
      end
      file:write( "{"..charE )
      local thandled = {}
      for i,v in ipairs( t ) do
         thandled[i] = true
         -- escape functions and userdata
         if type( v ) ~= "userdata" then
            -- only handle value
            if type( v ) == "table" then
               if not lookup[v] then
                  table.insert( tables, v )
                  lookup[v] = #tables
               end
               file:write( charS.."{"..lookup[v].."},"..charE )
            elseif type( v ) == "function" then
               file:write( charS.."loadstring("..exportstring(string.dump( v )).."),"..charE )
            else
               local value =  ( type( v ) == "string" and exportstring( v ) ) or tostring( v )
               file:write(  charS..value..","..charE )
            end
         end
      end
      for i,v in pairs( t ) do
         -- escape functions and userdata
         if (not thandled[i]) and type( v ) ~= "userdata" then
            -- handle index
            if type( i ) == "table" then
               if not lookup[i] then
                  table.insert( tables,i )
                  lookup[i] = #tables
               end
               file:write( charS.."[{"..lookup[i].."}]=" )
            else
               local index = ( type( i ) == "string" and "["..exportstring( i ).."]" ) or string.format( "[%d]",i )
               file:write( charS..index.."=" )
            end
            -- handle value
            if type( v ) == "table" then
               if not lookup[v] then
                  table.insert( tables,v )
                  lookup[v] = #tables
               end
               file:write( "{"..lookup[v].."},"..charE )
            elseif type( v ) == "function" then
               file:write( "loadstring("..exportstring(string.dump( v )).."),"..charE )
            else
               local value =  ( type( v ) == "string" and exportstring( v ) ) or tostring( v )
               file:write( value..","..charE )
            end
         end
      end
      file:write( "},"..charE )
   end
   file:write( "}" )
   -- Return Values
   -- return stringtable from string
   if not filename then
      -- set marker for stringtable
      return file.str.."--|"
   -- return stringttable from file
   elseif filename == true or filename == 1 then
      file:seek ( "set" )
      -- no need to close file, it gets closed and removed automatically
      -- set marker for stringtable
      return file:read( "*a" ).."--|"
   -- close file and return 1
   else
      file:close()
      return 1
   end
end

--// The Load Function
function table.load( sfile )
   -- catch marker for stringtable
   if string.sub( sfile,-3,-1 ) == "--|" then
      tables,err = loadstring( sfile )
   else
      tables,err = loadfile( sfile )
   end
   if err then return _,err
   end
   tables = tables()
   for idx = 1,#tables do
      local tolinkv,tolinki = {},{}
      for i,v in pairs( tables[idx] ) do
         if type( v ) == "table" and tables[v[1]] then
            table.insert( tolinkv,{ i,tables[v[1]] } )
         end
         if type( i ) == "table" and tables[i[1]] then
            table.insert( tolinki,{ i,tables[i[1]] } )
         end
      end
      -- link values, first due to possible changes of indices
      for _,v in ipairs( tolinkv ) do
         tables[idx][v[1]] = v[2]
      end
      -- link indices
      for _,v in ipairs( tolinki ) do
         tables[idx][v[2]],tables[idx][v[1]] =  tables[idx][v[1]],nil
      end
   end
   return tables[1]
end
-- close do
end
--------------------------- End of table saving stuff ------------------------


---------------------------------------- Create the function mappings -----------------------------------
function Attach()
	cmdsData = {"Attach"}
	CallFunctionOnOther(cmdsData)
end


function OnDriverInit(tmsg)
	return(C4:OnDriverInit(unpack(tmsg, 2)))
end

--------------------------- start of C4 stuff ------------------------
-------  Stuff shared between sender/receiver   -------

needReplyCount = 0

function ProcessDataIn(data)
	print("In ProcessCmdIn, data is " .. data)
	local tmsg = table.load(data)
	if (tmsg[1] == "Return") then
		needReplyCount = needReplyCount - 1
		return tmsg[2], tmsg[3], tmsg[4], tmsg[5], tmsg[6]
	end
	-- this is the case where we got a function call on us - call function and return data
	local func = _G[tmsg[1]];
	local retData = {"Return"}
	if (func ~= nil) then
		print("Calling function " .. tmsg[1])
		local status, r1, r2, r3, r4, r5 = pcall(func, tmsg)
		if (status) then
			print("Function " .. tmsg[1] .. " called")
			retData = {"Return", r1, r2, r3, r4, r5}
		else
			print("Function " .. tmsg[1] .. " raised an error - check supplied parameters")
			retData = {"Return", r1}
		end
	else
		print("Function " .. tmsg[1] .. " unknown")
	end
	local toSend = table.save(retData) .. "\r\n"
	print("Sending: " .. toSend)
	debugSocket:send(toSend)
	if (needReplyCount > 0) then
		-- this is the case were we sent a cmd, but we didn't get a return yet
		return(ReceiveFromOtherSide())
	end
end

function ReceiveFromOtherSide()
	local shouldReceive = true
	while (shouldReceive) do
		local data, e = debugSocket:receive()
		if (e) then
			if (e == "timeout") then
				--print("timeout of select occurred, touching pid")
			else
				print("Socket has error - session ended")
				debugSocket = nil
				C4:KillTimer(CheckForIncomingDataTimer)
				shouldReceive = false
			end
		elseif (not e) then
			print("Processing data " .. data)
			return(ProcessDataIn(data))
		end
	end
end

function CallFunctionOnOther(data)
	local toSend = table.save(data) .. "\r\n"
	print("Sending: " .. toSend)
	debugSocket:send(toSend)
	needReplyCount = needReplyCount + 1
	return(ReceiveFromOtherSide())
end

-------  End of shared stuff   -------

-- Override the locally declared functions, pass to the other side for all functions that we call...

-- We still need to call OnTimerExpired on the local side, to ensure that we handle incoming data properly
function OnTimerExpired(idTimer)
	if (idTimer == CheckForIncomingDataTimer) then
		-- Case for when timer is for checking debug socket
		sData = socket.select({debugSocket}, nil, 1)
		while((sData ~= nil) and (sData[1] ~= nil) and (CheckForIncomingDataTimer ~= 0)) do
			print("Socket has data - receiving")
			ReceiveFromOtherSide()
			sData = socket.select({debugSocket}, nil, 1)
		end
		return
	end
	CallFunctionOnOther({"OnTimerExpired", idTimer})
end

local C4Callees = {"DoPersistSave", "ExecuteCommand", "ListEvent", "ListMIBReceived", "ListNewControl",
"ListNewList", "OnBindingChanged", "OnConnectionStatusChanged", "OnDriverDestroyed", "OnNetworkBindingChanged",
"OnPoll", "OnPropertyChanged", "OnReflashLockGranted", "OnReflashLockRevoked", "OnVariableChanged",
"OnWatchedVariableChanged", "OnZigbeeOnlineStatusChanged", "OnZigbeePacketIn", "OnZigbeePacketFailed",
"OnZigbeePacketSuccess", "ReceivedFromNetwork", "ReceivedFromProxy", "ReceivedFromSerial", "UIRequest",
}


for k,v in ipairs(C4Callees) do
  _G[v] = function(...) return(CallFunctionOnOther({v, unpack(arg)})) end
end

print("Attempting connection to host '" ..host.. "' and port " ..port.. "...")
debugSocket = connect(host, port)
if (debugSocket == nil) then
	print("Connection to host failed.  Verify machine " ..host.. " is running debugger")
	print("Debugging ended - returning back to director driver")
	return
end
print("Connected to debugger")
debugSocket:settimeout(25)
CheckForIncomingDataTimer = C4:AddTimer("1", "SECONDS", true)
if (debugSocket ~= nil) then
	local functable = {}

	-- Don't pass EnableRemoteDebugging and DisableRemoteDebugging to the other side...
	local ignoretable = {
	     EnableRemoteDebugging = true,
	     DisableRemoteDebugging = true,
	     }

	for k,v in pairs(_G.LuaC4Object) do
		if (ignoretable[k] == nil) then
		  table.insert(functable, k)
		end
	end
	CallFunctionOnOther({"CreateC4FunctionMap", functable})
end

function SetProperty(name, value)
	if (debugSocket ~= nil) then
		CallFunctionOnOther({"SetProperty", {name, value}})
	end
end

function SetGlobal(name, value)
	if (debugSocket ~= nil) then
		CallFunctionOnOther({"SetGlobal", {name, value}})
	end
end

function OnEndDebugSession()
	if (debugSocket ~= nil) then
		debugSocket:close()
		debugSocket = nil
	end
end


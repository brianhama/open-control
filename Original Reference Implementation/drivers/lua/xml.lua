module(..., package.seeall)

-----------------------------------------------------------------------------------------
-- LUA only XmlParser from Alexander Makeev
-----------------------------------------------------------------------------------------
XmlParser = {VERSION="1"};

function XmlParser:ToXmlString(value)
	-- We need a more sophisticated escape algorithm that can handle
	-- multi-byte UTF-8 characters correctly!
	if(value == nil) then
	  err("Attempt to XmlParser::ToXmlString a nil value")
	  return ""
	end
	
	return C4:XmlEscapeString(value)
--
--	value = string.gsub (value, "&", "&amp;");		-- '&' -> "&amp;"
--	value = string.gsub (value, "<", "&lt;");		-- '<' -> "&lt;"
--	value = string.gsub (value, ">", "&gt;");		-- '>' -> "&gt;"
--	--value = string.gsub (value, "'", "&apos;");	-- '\'' -> "&apos;"
--	value = string.gsub (value, "\"", "&quot;");	-- '"' -> "&quot;"
--	-- replace non printable char -> "&#xD;"
-- 	value = string.gsub(value, "([^%w%&%;%p%\t% ])",
--       	function (c) 
--       		return string.format("&#x%X;", string.byte(c)) 
--       		--return string.format("&#x%02X;", string.byte(c)) 
--       		--return string.format("&#%02d;", string.byte(c)) 
--       	end);
--	return value;
--
end

function XmlParser:FromXmlString(value)
  	value = string.gsub(value, "&#x([%x]+)%;",
      	function(h) 
      		return string.char(tonumber(h,16)) 
      	end);
  	value = string.gsub(value, "&#([0-9]+)%;",
      	function(h) 
      		return string.char(tonumber(h,10)) 
      	end);
	value = string.gsub (value, "&quot;", "\"");
	value = string.gsub (value, "&apos;", "'");
	value = string.gsub (value, "&gt;", ">");
	value = string.gsub (value, "&lt;", "<");
	value = string.gsub (value, "&amp;", "&");
	return value;
end
   
function XmlParser:ParseArgs(s)
  local arg = {}
  string.gsub(s, "([%w:]+)=([\"'])(.-)%2", function (w, _, a)
    	arg[w] = self:FromXmlString(a);
  	end)
  return arg
end

function XmlParser:ParseXmlText(xmlText)
  local stack = {}
  local top = {Name=nil,Value=nil,Attributes={},ChildNodes={}}
  table.insert(stack, top)
  local ni,c,label,xarg, empty
  local i, j = 1, 1
  while true do
    ni,j,c,label,xarg, empty = string.find(xmlText, "<(%/?)([%w:]+)(.-)(%/?)>", i)
    if not ni then break end
    local text = string.sub(xmlText, i, ni-1);
    if not string.find(text, "^%s*$") then
      top.Value=(top.Value or "")..self:FromXmlString(text);
    end
    if empty == "/" then  -- empty element tag
      table.insert(top.ChildNodes, {Name=label,Value=nil,Attributes=self:ParseArgs(xarg),ChildNodes={}})
    elseif c == "" then   -- start tag
      top = {Name=label, Value=nil, Attributes=self:ParseArgs(xarg), ChildNodes={}}
      table.insert(stack, top)   -- new level
      --dbg("openTag ="..top.Name);
    else  -- end tag
      local toclose = table.remove(stack)  -- remove top
      --dbg("closeTag="..toclose.Name);
      top = stack[#stack]
      if #stack < 1 then
        error("XmlParser: nothing to close with "..label)
      end
      if toclose.Name ~= label then
        error("XmlParser: trying to close "..toclose.Name.." with "..label)
      end
      table.insert(top.ChildNodes, toclose)
    end
    i = j+1
  end
  local text = string.sub(xmlText, i);
  if not string.find(text, "^%s*$") then
      stack[#stack].Value=(stack[#stack].Value or "")..self:FromXmlString(text);
  end
  if #stack > 1 then
    error("XmlParser: unclosed "..stack[stack.n].Name)
  end
  return stack[1].ChildNodes[1];
end

function XmlParser:ParseXmlFile(xmlFileName)
	local hFile,err = io.open(xmlFileName,"r");
	if (not err) then
		local xmlText=hFile:read("*a"); -- read file content
		io.close(hFile);
        return self:ParseXmlText(xmlText),nil;
	else
		return nil,err;
	end
end


function XmlParser:PrintTable(tab, level)
   local newlevel = level + 1
   for x,y in pairs(tab) do
        if (type(y) == "table") then
          XmlParser:PrintTable(y, newlevel)
        else
	 if (x == nil) then x = "nil" end
	 if (y == nil) then y = "nil" end
	 dbg("level: " .. newlevel .. " key=" .. tostring(x) .. " val=" .. tostring(y))
        end
    end
end

function XmlParser:BuildSimpleXml(tag, tData, escapeValue)
	local xml = ""
	
	if (tag ~= nil) then
		xml = "<" .. tag .. ">"
	end
	
	if (escapeValue) then
		for i,v in pairs(tData) do
			xml = xml .. "<" .. i .. ">" .. XmlParser:ToXmlString(v) .. "</" .. i .. ">"
		end
	else
		for i,v in pairs(tData) do
			xml = xml .. "<" .. i .. ">" .. v .. "</" .. i .. ">"
		end
	end
	
	if (tag ~= nil) then
		xml = xml .. "</" .. tag .. ">"
	end
	return xml
end

--
-- The following is a more or less duplicate implementation of the above, encoded in a string.
-- This is required to support c4i's from 2.x in 2.6 and up.  These old c4i's require this module
-- but then call loadstring() with this variable.  This can be removed once a direct upgrade path
-- from 2.5.x and earlier is no longer supported.
--
XML_LIBRARY_CHUNK=[[
-----------------------------------------------------------------------------------------
-- LUA only XmlParser from Alexander Makeev
-----------------------------------------------------------------------------------------
XmlParser = {VERSION="1"};

function XmlParser:ToXmlString(value)
	-- We need a more sophisticated escape algorithm that can handle
	-- multi-byte UTF-8 characters correctly!
	return C4:XmlEscapeString(value)
--
--	value = string.gsub (value, "&", "&amp;");		-- '&' -> "&amp;"
--	value = string.gsub (value, "<", "&lt;");		-- '<' -> "&lt;"
--	value = string.gsub (value, ">", "&gt;");		-- '>' -> "&gt;"
--	--value = string.gsub (value, "'", "&apos;");	-- '\'' -> "&apos;"
--	value = string.gsub (value, "\"", "&quot;");	-- '"' -> "&quot;"
--	-- replace non printable char -> "&#xD;"
-- 	value = string.gsub(value, "([^%w%&%;%p%\t% ])",
--       	function (c) 
--       		return string.format("&#x%X;", string.byte(c)) 
--       		--return string.format("&#x%02X;", string.byte(c)) 
--       		--return string.format("&#%02d;", string.byte(c)) 
--       	end);
--	return value;
--
end

function XmlParser:FromXmlString(value)
  	value = string.gsub(value, "&#x([%x]+)%;",
      	function(h) 
      		return string.char(tonumber(h,16)) 
      	end);
  	value = string.gsub(value, "&#([0-9]+)%;",
      	function(h) 
      		return string.char(tonumber(h,10)) 
      	end);
	value = string.gsub (value, "&quot;", "\"");
	value = string.gsub (value, "&apos;", "'");
	value = string.gsub (value, "&gt;", ">");
	value = string.gsub (value, "&lt;", "<");
	value = string.gsub (value, "&amp;", "&");
	return value;
end
   
function XmlParser:ParseArgs(s)
  local arg = {}
  string.gsub(s, "([%w:]+)=([\"'])(.-)%2", function (w, _, a)
    	arg[w] = self:FromXmlString(a);
  	end)
  return arg
end

function XmlParser:ParseXmlText(xmlText)
  local stack = {}
  local top = {Name=nil,Value=nil,Attributes={},ChildNodes={}}
  table.insert(stack, top)
  local ni,c,label,xarg, empty
  local i, j = 1, 1
  while true do
    ni,j,c,label,xarg, empty = string.find(xmlText, "<(%/?)([%w:]+)(.-)(%/?)>", i)
    if not ni then break end
    local text = string.sub(xmlText, i, ni-1);
    if not string.find(text, "^%s*$") then
      top.Value=(top.Value or "")..self:FromXmlString(text);
    end
    if empty == "/" then  -- empty element tag
      table.insert(top.ChildNodes, {Name=label,Value=nil,Attributes=self:ParseArgs(xarg),ChildNodes={}})
    elseif c == "" then   -- start tag
      top = {Name=label, Value=nil, Attributes=self:ParseArgs(xarg), ChildNodes={}}
      table.insert(stack, top)   -- new level
      --dbg("openTag ="..top.Name);
    else  -- end tag
      local toclose = table.remove(stack)  -- remove top
      --dbg("closeTag="..toclose.Name);
      top = stack[#stack]
      if #stack < 1 then
        error("XmlParser: nothing to close with "..label)
      end
      if toclose.Name ~= label then
        error("XmlParser: trying to close "..toclose.Name.." with "..label)
      end
      table.insert(top.ChildNodes, toclose)
    end
    i = j+1
  end
  local text = string.sub(xmlText, i);
  if not string.find(text, "^%s*$") then
      stack[#stack].Value=(stack[#stack].Value or "")..self:FromXmlString(text);
  end
  if #stack > 1 then
    error("XmlParser: unclosed "..stack[stack.n].Name)
  end
  return stack[1].ChildNodes[1];
end

function XmlParser:ParseXmlFile(xmlFileName)
	local hFile,err = io.open(xmlFileName,"r");
	if (not err) then
		local xmlText=hFile:read("*a"); -- read file content
		io.close(hFile);
        return self:ParseXmlText(xmlText),nil;
	else
		return nil,err;
	end
end


function XmlParser:PrintTable(tab, level)
   local newlevel = level + 1
   for x,y in pairs(tab) do
        if (type(y) == "table") then
          PrintTable(y, newlevel)
        else
	 if (x == nil) then x = "nil" end
	 if (y == nil) then y = "nil" end
	 dbg(newlevel .. "key=" .. tostring(x) .. " val=" .. tostring(y))
        end
    end
end

return XmlParser

]]

return XmlParser


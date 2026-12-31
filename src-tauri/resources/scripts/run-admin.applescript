-- StackPort: runs one shell script with administrator privileges.
-- argv: prompt text, script path, script arguments…
on run argv
	set promptText to item 1 of argv
	set commandLine to "/bin/sh " & quoted form of (item 2 of argv)
	repeat with i from 3 to (count of argv)
		set commandLine to commandLine & " " & quoted form of (item i of argv)
	end repeat
	return do shell script commandLine with prompt promptText with administrator privileges
end run

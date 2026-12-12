on run
    set installer to POSIX path of (path to me) & "Contents/MacOS/herdr-gitui"
    try
        set messageText to do shell script (quoted form of installer)
    on error errorText
        display alert "GitUI for Herdr" message errorText as critical
        return
    end try
    display alert "GitUI for Herdr" message messageText as informational
end run

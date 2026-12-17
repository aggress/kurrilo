# kurrilo's shell integration for PowerShell 5.1 and 7: OSC 133 marks around each prompt and
# command, and the folder (OSC 7). kurrilo runs it after your profile when it picks the shell; a `command` in the
# config starts one without it.
& {
 # The pane's secret, out of the environment first, so nothing started from here inherits it.
    $secret = $env:KURRILO_PANE_SECRET
    Remove-Item Env:KURRILO_PANE_SECRET -ErrorAction Ignore
    # Constrained Language Mode can't call PSReadLine's methods; the shell stays as it is.
    if ($ExecutionContext.SessionState.LanguageMode -ne 'FullLanguage') { return }
    # Run twice, its prompt and reader would call themselves.
    if ($Global:__kurrilo) { return }
    $Global:__kurrilo = @{ Prompt = $function:prompt; Id = -1; E = [char]27; A = [char]7 }
    # The folder again with the secret, which proves kurrilo's own integration sent it.
    if ($secret) { $Global:__kurrilo.Proof = { param($url) "$([char]27)]6973;$secret;$url$([char]7)" }.GetNewClosure() }
    function Global:prompt {
        $ok = $?
        Set-StrictMode -Off
        $code = $Global:LASTEXITCODE
        $k = $Global:__kurrilo
        $last = Get-History -Count 1
        # This script, which PowerShell lists as the session's first command, leaves the history at the first prompt.
        if ($k.Id -eq -1 -and $last.CommandLine -like "# kurrilo's shell integration*") {
            Clear-History -Id $last.Id
            $last = $null
        }
        $out = ''
        # A command ran since the last prompt: how it ended.
        if ($k.Id -ne -1 -and $last -and $last.Id -ne $k.Id) {
            $out += "$($k.E)]133;D;$(if ($ok) { 0 } elseif ($code) { $code } else { 1 })$($k.A)"
        }
        $k.Id = if ($last) { $last.Id } else { 0 }
        $loc = $ExecutionContext.SessionState.Path.CurrentLocation
        # Somewhere that isn't a folder replaces what a command may have reported, and new tabs take none.
        $url = 'kurrilo:none'
        if ($loc.Provider.Name -eq 'FileSystem') { try { $url = ([uri]$loc.ProviderPath).AbsoluteUri } catch {} }
        $out += "$($k.E)]7;$url$($k.A)"
        if ($k.Proof) { $out += & $k.Proof $url }
        # Your prompt sees how the command went, as without kurrilo.
        $Global:LASTEXITCODE = $code
        if (-not $ok) { Write-Error '' -ErrorAction Ignore }
        $shown = & $k.Prompt
        $Global:LASTEXITCODE = $code
        "$out$($k.E)]133;A$($k.A)$shown$($k.E)]133;B$($k.A)"
    }
    # The command line as it starts, through PSReadLine, if it is loaded (pwsh leaves it out for a screen reader): each
 # line Enter accepts that isn't blank, a repeat too, which PSReadLine's history handler skips. A line your
    # history handler, or PSReadLine's default, keeps out of the history file (a password, a token) goes without its
    # text, as does one too long for the terminal to read. The secret just before it proves it is this shell's.
    if (-not (Get-Module PSReadLine)) { return }
    $Global:__kurrilo.ReadLine = $function:PSConsoleHostReadLine
    $Global:__kurrilo.Keep = (Get-PSReadLineOption).AddToHistoryHandler
    # Your handler, or PSReadLine's default (5.1's has none: every line), asked once a line: what it answered is kept
    # for the line it was asked about.
    $Global:__kurrilo.Ask = {
        param($line)
        $k = $Global:__kurrilo
        # PSReadLine keeps the handler as a .NET delegate, which `&` can't call.
        $keep = if ($k.Keep) { $k.Keep.Invoke($line) }
        elseif ([Microsoft.PowerShell.PSConsoleReadLine].GetMethod('GetDefaultAddToHistoryOption')) {
            [Microsoft.PowerShell.PSConsoleReadLine]::GetDefaultAddToHistoryOption($line)
        } else { $true }
        $k.Kept = $line, $keep
        $keep
    }
    Set-PSReadLineOption -AddToHistoryHandler { param($line) & $Global:__kurrilo.Ask $line }
    function Global:PSConsoleHostReadLine {
        $line = & $Global:__kurrilo.ReadLine
        # Nothing here may lose the line: a handler that throws sends no report.
        try {
            Set-StrictMode -Off
            $k = $Global:__kurrilo
            if ("$line".Trim()) {
                $keep = if ($k.Kept -and $k.Kept[0] -ceq $line) { $k.Kept[1] } else { & $k.Ask $line }
                $k.Kept = $null
                $url = ''
                if ("$keep" -in 'MemoryAndFile', 'True') {
                    # 5.1 throws on a cut that splits a surrogate pair: then the report goes without the text.
                    $u = try { [uri]::EscapeDataString($line.Substring(0, [Math]::Min($line.Length, 1000))) } catch { '' }
                    # The terminal drops an OSC 133 over 2,048 bytes, which would leave the proof for the output's.
                    if ($u -and $u.Length -le 2000) { $url = ";cmdline_url=$u" }
                }
                $proof = if ($k.Proof) { & $k.Proof 'C' }
                [Console]::Write("$proof$($k.E)]133;C$url$($k.A)")
            }
        } catch {}
        $line
    }
}

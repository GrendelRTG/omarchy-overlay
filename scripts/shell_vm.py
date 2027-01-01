#!/usr/bin/env python3
"""Set, clear or show a test account's own Windows shell (the per-user Winlogon "Shell"
value), and sign that account in, from the Linux host, for the explorer-free shell probes.

Works whether or not the account is signed in: its registry hive is edited where it is
loaded, or loaded from NTUSER.DAT for the edit. Runs through scripts/vm.py (as SYSTEM).

    uv run python scripts/shell_vm.py set 'C:\\Users\\worktest\\OmarchyOverlay\\OmarchyShell.exe'
    uv run python scripts/shell_vm.py clear
    uv run python scripts/shell_vm.py status
    uv run python scripts/shell_vm.py signin    # restart the VM; worktest signs in by itself
"""
import argparse
import pathlib
import subprocess
import sys
import tempfile

HERE = pathlib.Path(__file__).resolve().parent


def quote(value):
    return "'" + str(value).replace("'", "''") + "'"


def run(vm, source):
    with tempfile.NamedTemporaryFile("w", suffix=".ps1", delete=False) as script:
        script.write(source)
    try:
        result = subprocess.run(
            ["uv", "run", "python", str(HERE / "vm.py"), "--vm", vm, "ps", "@" + script.name],
            text=True, capture_output=True,
        )
    finally:
        pathlib.Path(script.name).unlink()
    if result.returncode:
        sys.exit(result.stderr or result.stdout)
    return result.stdout.strip()


def with_hive(user, body):
    """PowerShell that runs `body` with $winlogon set to the user's Winlogon key path."""
    return f"""
$ErrorActionPreference = 'Stop'
$sid = (New-Object Security.Principal.NTAccount({quote(user)})).Translate([Security.Principal.SecurityIdentifier]).Value
$root = "Registry::HKEY_USERS\\$sid"
$loaded = Test-Path $root
if (-not $loaded) {{
    reg load HKU\\OverlayProbe "C:\\Users\\{user}\\NTUSER.DAT" | Out-Null
    $root = 'Registry::HKEY_USERS\\OverlayProbe'
}}
try {{
    $winlogon = "$root\\Software\\Microsoft\\Windows NT\\CurrentVersion\\Winlogon"
    {body}
}} finally {{
    if (-not $loaded) {{ [gc]::Collect(); reg unload HKU\\OverlayProbe | Out-Null }}
}}
"""


STATUS = """
$value = (Get-ItemProperty -Path $winlogon -Name Shell -ErrorAction SilentlyContinue).Shell
if ($value) { $value } else { '(explorer, default)' }
"""


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--vm", default="Windows 11")
    parser.add_argument("--user", default="worktest")
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("set").add_argument("shell", help="Guest path of the program to run as the shell")
    commands.add_parser("clear")
    commands.add_parser("status")
    commands.add_parser("signin", help="Make the account sign in automatically, then restart the VM")
    options = parser.parse_args()

    if options.command == "set":
        # New-Item -Force would empty an existing key, so it is only made when missing.
        body = f"""
if (-not (Test-Path $winlogon)) {{ New-Item -Path $winlogon | Out-Null }}
Set-ItemProperty -Path $winlogon -Name Shell -Value {quote(options.shell)}
{STATUS}"""
    elif options.command == "clear":
        body = f"""
Remove-ItemProperty -Path $winlogon -Name Shell -ErrorAction SilentlyContinue
{STATUS}"""
    elif options.command == "status":
        body = STATUS
    else:
        # Automatic sign-in is a test-VM convenience: the test accounts have no password.
        print(run(options.vm, f"""
$key = 'HKLM:\\SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\\Winlogon'
Set-ItemProperty $key AutoAdminLogon '1'
Set-ItemProperty $key ForceAutoLogon '1'
Set-ItemProperty $key DefaultUserName {quote(options.user)}
Set-ItemProperty $key DefaultDomainName $env:COMPUTERNAME
Set-ItemProperty $key DefaultPassword ''
# quser prints nothing under the guest agent, so restart: automatic sign-in applies at boot.
shutdown.exe /r /t 5 /f
'Restarting; {options.user} signs in automatically.'
"""))
        return
    print(run(options.vm, with_hive(options.user, body)))


main()

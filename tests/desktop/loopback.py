"""Disposable loopback fixture. Never interprets commands or uses user keys."""
import sys, asyncio, tempfile, secrets, json, os, codecs, subprocess
from pathlib import Path
sys.path.insert(0,str(Path(__file__).resolve().parents[2] / '.tools/ui-test/python'))
import asyncssh
token=secrets.token_hex(10)
server_key=asyncssh.generate_private_key('ssh-ed25519')
login_key=asyncssh.generate_private_key('ssh-ed25519')
class TestServer(asyncssh.SSHServer):
    def password_auth_supported(self):return True
    def public_key_auth_supported(self):return True
    def validate_password(self,u,p):return u=='fixture' and p==token
    def validate_public_key(self,u,k):return u=='fixture-key' and k==login_key.convert_to_public()
    def connection_requested(self,dest_host,dest_port,orig_host,orig_port):
        return dest_host in ('127.0.0.1', 'localhost')
async def vim_fixture(p, primary=False):
    # Keep shell scrollback behind the alternate screen. Use legacy mouse
    # reports (1002 without 1006), which xterm delivers as binary input.
    p.stdout.write('scrollback\n' * 150)
    p.channel.set_line_mode(False)
    try:
        if primary:
            # Vim with t_ti/t_te and mouse disabled still sets application keys and margins.
            rows = p.get_terminal_size()[1]
            p.stdout.write(f'\x1b[?1h\x1b=\x1b[?1004h\x1b[1;{rows}r')
        else:
            p.stdout.write('\x1b[?1049h\x1b[?1002h')
        p.stdout.write('\x1b[?12l\x1b[2J\x1b[HVIM-LINE-4\x1b[4;5H@\x1b[4;5H')
        report = ''
        while True:
            try: key = await p.stdin.read(1)
            except asyncssh.TerminalSizeChanged: continue
            if not key or key == 'q': break
            report = (report + key)[-6:]
            up = report.endswith('\x1bOA') if primary else len(report) == 6 and report.startswith('\x1b[M\x60')
            if up:
                p.stdout.write('\x1b[HVIM-LINE-1\x1b[4;5H')
            elif key == '\x16':
                p.stdout.write('\x1b[6;1HVISUAL-BLOCK\x1b[4;5H')
    finally:
        p.stdout.write('\x1b[?1004l\x1b[?1l\x1b>' if primary else '\x1b[?1002l\x1b[?1049l')
        p.channel.set_line_mode(True)
async def wsl_vim(p):
    cols,rows,*_=p.get_terminal_size()
    proc=subprocess.Popen(['wsl.exe','-d','Ubuntu','--','python3','tests/desktop/wsl_vim.py',str(cols),str(rows)],bufsize=0,stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.DEVNULL)
    p.channel.set_line_mode(False)
    async def keys():
        while True:
            try: data=await p.stdin.read(4096)
            except asyncssh.TerminalSizeChanged: continue
            if not data: break
            await asyncio.to_thread(proc.stdin.write,data.encode())
    task=asyncio.create_task(keys())
    try:
        decoder=codecs.getincrementaldecoder('utf8')('replace')
        while chunk:=await asyncio.to_thread(proc.stdout.read,16384):
            p.stdout.write(decoder.decode(chunk))
        await asyncio.to_thread(proc.wait)
    finally:
        task.cancel()
        await asyncio.gather(task,return_exceptions=True)
        proc.stdin.close()
        p.channel.set_line_mode(True)

async def install_dialog(p):
    p.channel.set_line_mode(False)
    async def response():
        answer=''
        while True:
            try: c=await p.stdin.read(1)
            except asyncssh.TerminalSizeChanged: continue
            if not c or c in '\r\n': return answer
            if c=='\x03': return 'cancel'
            answer+=c
    try:
        p.stdout.write('[sudo] password for fixture: ')
        if await response()!='fixtureOnly73': return
        p.stdout.write('\r\nIs this ok [y/d/N]: ')
        if await response()!='y': return
        for n in range(101):
            p.stdout.write(f'\r\x1b[2KInstalling : node-demo {n}%')
        p.stdout.write('\r\nYUM-COMPLETE\r\n')
    finally:
        p.channel.set_line_mode(True)
async def handle(p, home):
    if p.command is not None:
        if 'systemctl list-units' in p.command:
            p.stdout.write(
                "nginx.service loaded active running A high performance web server\n"
                "sshd.service loaded active running OpenBSD Secure Shell server\n"
                "worker.service loaded failed failed Background job worker\n"
                + ''.join(f"unit-{i:03}.service loaded active running Background service {i}\n" for i in range(85))
            )
        elif p.command.startswith("(systemctl restart -- 'nginx.service' "):
            p.stdout.write("@OK\n")
        elif p.command.startswith("(systemctl start -- 'worker.service' "):
            p.stdout.write("fixture: permission denied\n")
        elif p.command.startswith("(systemctl stop -- 'nginx.service' "):
            (home/'unexpected-stop').touch()
        elif 'tmux list-sessions' in p.command:
            p.stdout.write("deploy\t2\t1\t1700000100\nbuild\t1\t0\t1700000200\n")
        elif p.command.strip() == 'df -h':
            p.stdout.write("Filesystem      Size  Used Avail Use% Mounted on\n/dev/sda1       100G   30G   70G  30% /\n")
        elif 'PRETTY_NAME=' in p.command:
            p.stdout.write(
                "HOST=linux-prod-01\n"
                "OS=Ubuntu 24.04.1 LTS\n"
                "KERNEL=Linux 6.8.0-45-generic\n"
                "ARCH=x86_64\n"
                "CORES=8\n"
                "CPU=Intel Xeon Gold 6338\n"
                "IPS=127.0.0.1 192.168.9.230\n"
            )
        elif '/proc/loadavg' in p.command:
            p.stdout.write(
                "cpu  100 0 0 100 0 0 0 0 500 0\n"
                "MemTotal: 16777216 kB\n"
                "MemAvailable: 4194304 kB\n"
                "/dev/sda1 104857600 31457280 73400320 30% /\n"
                "0.50 0.18 0.32 1/2 7\n"
                "321.50 14.9\n"
                "@NET0\n"
                "Inter-|   Receive |  Transmit\n"
                " face |bytes packets errs drop fifo frame compressed multicast|bytes packets errs drop fifo colls carrier compressed\n"
                "    lo: 1000000 100 0 0 0 0 0 0 1000000 100 0 0 0 0 0 0\n"
                "  eth0: 10000 10 0 0 0 0 0 0 20000 20 0 0 0 0 0 0\n"
                "@END0\n"
                "cpu  120 0 0 175 5 0 0 0 600 0\n"
                "321.75 15.1\n"
                "@NET1\n"
                "Inter-|   Receive |  Transmit\n"
                " face |bytes packets errs drop fifo frame compressed multicast|bytes packets errs drop fifo colls carrier compressed\n"
                "    lo: 9999999 900 0 0 0 0 0 0 9999999 900 0 0 0 0 0 0\n"
                "  eth0: 42768 30 0 0 0 0 0 0 30240 25 0 0 0 0 0 0\n"
                "@END1\n"
                "@SWAP\n"
                "SwapTotal: 4194304 kB\n"
                "SwapFree: 3145728 kB\n"
                "@ENDSWAP\n"
                "@DISKS\n"
                "/dev/sda1 ext4 104857600 31457280 73400320 30% /\n"
                "/dev/sdb1 xfs 209715200 104857600 104857600 50% /data\n"
                "@ENDDISKS\n"
                "@PROCS\n"
                "  PID USER     %CPU %MEM COMMAND\n"
                " 1024 www-data 12.5  3.1 nginx\n"
                "  512 root      2.0  1.4 sshd\n"
                "@ENDPROCS\n"
                "@PROCS_MEM\n"
                "  PID USER     %CPU %MEM COMMAND\n"
                " 2048 java      4.0 38.2 java\n"
                " 1024 www-data 12.5  3.1 nginx\n"
                "@ENDPROCS_MEM\n"
                "@PORTS\n"
                "tcp LISTEN 0 511 0.0.0.0:80 0.0.0.0:* users:((\"nginx\",pid=1024,fd=6))\n"
                "tcp LISTEN 0 128 0.0.0.0:22 0.0.0.0:* users:((\"sshd\",pid=512,fd=3))\n"
                "@ENDPORTS\n"
            )
        p.exit(0)
        return
    p.stdout.write('\x1b[1;34mNovaShell · SSH integration test\x1b[0m\n')
    p.stdout.write('Local test server • no system commands are executed.\n\n\x1b[32mfixture@localhost\x1b[0m:\x1b[34m~\x1b[0m$ ')
    while True:
        try:line=await p.stdin.readline()
        except asyncssh.TerminalSizeChanged:continue
        if not line or line.strip()=='exit': break
        if line.strip()=='touch refresh-test.txt':
            (home/'refresh-test.txt').write_text('temporary')
        if line.strip()=='rm refresh-test.txt':
            await asyncio.sleep(0.85)
            (home/'refresh-test.txt').unlink(missing_ok=True)
        if line.strip()=='docker logs orders':
            p.stdout.write('12:34:00 TRACE cache lookup\n12:34:01 DEBUG SELECT * FROM orders\n12:34:02 INFO request received\n12:34:03 WARN Slow response, trace=ID.42\n12:34:04 ERROR Timeout ID.42\n12:34:05 FATAL 数据库不可用\n')
        if line.strip() in ("journalctl -xeu 'nginx.service' -n 80 -f", 'docker compose logs -f api','tail -f output.log','tail -F app.log',"tail -n 100 -f '/readme.txt'"):
            p.channel.set_line_mode(False)
            try:
                p.stdout.write('FOLLOW-STARTED\r\n')
                while True:
                    try: key=await p.stdin.read(1)
                    except asyncssh.TerminalSizeChanged: continue
                    if not key or key=='\x03':
                        p.stdout.write('STOPPED '+line.strip()+'\r\n')
                        break
            finally:
                p.channel.set_line_mode(True)
        if line.strip()=='log-fixture':
            prefix='2026-12-31T09:31:02.264+08:00 DEBUG 2563822 --- [case-management] [ scheduling-1] c.w.b.Mapper    : '
            p.stdout.write(prefix+'==> Preparing: SELECT '+('id, job_id, '*24)+"state FROM jobs WHERE state = '就绪' FETCH FIRST 1 ROWS ONLY\n")
            p.stdout.write(prefix+'<==     Total: 0\n')
            await asyncio.sleep(1.4)
            p.stdout.write(prefix+'LOG-LIVE-OK\n')
        if line.strip()=='long-prompt':
            cols,rows,*_=p.get_terminal_size()
            p.stdout.write('scroll\n'*rows + 'root@fixture:/'+ 'customs/'.ljust(max(8,cols-19),'a')+'# ')
            continue
        if line.strip().startswith('if [ -n') and '__NOVASHELL_PS1' in line and 'unset' not in line:
            p.stdout.write('root@fixture:/customs# \n└─ ')
            continue
        if line.strip()=='apt install demo':
            p.channel.set_line_mode(False)
            try:
                p.stdout.write('Do you want to continue? [Y/n] ')
                while True:
                    try: answer=await p.stdin.read(1)
                    except asyncssh.TerminalSizeChanged: continue
                    if not answer or answer=='\x03':
                        p.stdout.write('\r\nAPT-CANCELLED\r\n')
                        break
            finally:
                p.channel.set_line_mode(True)
        if line.strip()=='sudo yum install node-demo':
            await install_dialog(p)
        if os.environ.get('NOVASHELL_WSL_TEST')=='1':
            if line.strip()=='vim sample.txt':
                await wsl_vim(p)
            if line.strip()=='apt -s install vim':
                cmd=await asyncio.to_thread(subprocess.run,['wsl.exe','-d','Ubuntu','--','env','LC_ALL=C','apt','-s','install','vim'],
                    stdout=subprocess.PIPE,stderr=subprocess.DEVNULL,timeout=20)
                output=cmd.stdout
                p.stdout.write(output.decode(errors='replace'))
                if cmd.returncode==0:p.stdout.write('APT-SIMULATION-OK\n')
        if line.strip() in ('vim-fixture', 'vim-primary'):
            await vim_fixture(p, line.strip() == 'vim-primary')
        if line.strip()=='timing-test':
            p.stdout.write('\x1b]133;C\x07timing-output\n\x1b]133;D;0\x07')
        if line.strip()=='report':
            p.stdout.write('\x1b]7;file://localhost/configs\x07')
        if line.strip()=='cd-title':
            p.stdout.write('\x1b]0;fixture@localhost: /文档\x07')
        if line.strip()=='burst':
            for i in range(128):
                p.stdout.write(('x'*60+'\n')*384)
                await p.stdout.drain()
            p.stdout.write('BURST_COMPLETE\n')
        p.stdout.write('RECEIVED-OK '+line.strip()+'\n\x1b[32mfixture@localhost\x1b[0m:\x1b[34m~\x1b[0m$ ')
    p.exit(0)
async def main():
    with tempfile.TemporaryDirectory() as root:
        home=Path(root)/'home'
        home.mkdir()
        (home/'readme.txt').write_text('test')
        (home/'readme.bak').write_text('test\nupdated-config-line')
        # Valid minimal 1x1 blue PNG for SFTP built-in image preview test
        import base64
        (home/'logo.png').write_bytes(base64.b64decode('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg=='))
        (home/'文档').mkdir()
        (home/'文档'/'nested.log').write_text('deep-search-ok')
        (Path(root)/'拖入.txt').write_bytes(b'file-test')
        (Path(root)/'目录').mkdir()
        (Path(root)/'目录'/'nested.txt').write_bytes(b'dir-test')
        key=Path(root)/'测试密钥'
        login_key.write_private_key(str(key),passphrase=token)
        s=await asyncssh.listen('127.0.0.1',0,server_factory=TestServer,server_host_keys=[server_key],process_factory=lambda p:handle(p,home),sftp_factory=lambda c:asyncssh.SFTPServer(c,chroot=str(home)))
        print(json.dumps(dict(pin=server_key.get_fingerprint(),port=s.get_port(),token=token,path=str(key))),flush=True)
        await asyncio.to_thread(sys.stdin.readline)
        s.close()
        await s.wait_closed()
asyncio.run(main(),loop_factory=asyncio.SelectorEventLoop)

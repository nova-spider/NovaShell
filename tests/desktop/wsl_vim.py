"""Optional integration test. Run a fixed restricted Vim on a disposable Linux PTY."""
import os, pty, select, sys, tempfile, termios
from pathlib import Path

with tempfile.TemporaryDirectory() as tmp:
    os.chdir(tmp)
    path = Path('sample.txt')
    path.write_text(''.join('LINUX-LINE-%03d\n' % n for n in range(1,501)))
    pid, fd = pty.fork()
    if not pid:
        termios.tcsetwinsize(0, (int(sys.argv[2]),int(sys.argv[1])))
        os.environ.update(TERM='xterm-256color', HOME=tmp, LANG='C.UTF-8')
        os.execv('/usr/bin/vim', ['vim','-Z','-X','-Nu','NONE','-n','-i','NONE','--noplugin',
                                   '-c','set mouse=a notermguicolors',str(path)])
    while True:
        ready, _, _ = select.select([0, fd], [], [], 25)
        if not ready:
            break
        try:
            if fd in ready:
                buf = os.read(fd, 16384)
                if not buf: break
                os.write(1,buf)
            if 0 in ready:
                data = os.read(0,4096)
                if not data: break
                os.write(fd,data)
        except OSError:
            break
    os.close(fd)
    os.waitpid(pid,0)
    if path.read_text().startswith('已修改-LINUX-LINE-001\n'):
        print('LINUX-VIM-SAVED')

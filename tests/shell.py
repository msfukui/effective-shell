import fcntl
import os
import pty
import select
import struct
import subprocess
import sys
import termios
import time


def read_for(seconds):
    end = time.monotonic() + seconds
    output = bytearray()
    while time.monotonic() < end and select.select([master], [], [], max(0, end - time.monotonic()))[0]:
        chunk = os.read(master, 65536)
        if not chunk:
            break
        output.extend(chunk)
    return bytes(output)


def send(keys, seconds=0.3):
    os.write(master, keys)
    return read_for(seconds)


binary = os.environ.get("EFFECTIVE_BINARY", "target/release/effective-shell")
theme = os.environ.get("EFFECTIVE_THEME")
matrix = theme != 'fireworks'
command_line = [binary] + (['--theme', theme] if theme else [])


def check_input(output, hits):
    assert b'\x1b7' in output, output[:200]
    if matrix:
        assert b'HITS' not in output and b'ALL CLEAR' not in output
        assert b'\x1b[97m' in output and b'\x1b[38;5;22m' in output, output[:200]
    else:
        assert f'{hits} HITS'.encode() in output, output[:200]


for shell in sys.argv[1:] or ['bash', 'zsh']:
    master, slave = pty.openpty()
    fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack('HHHH', 24, 80, 0, 0))
    env = dict(skip_global_compinit='1', EFFECTIVE_TEST_DIR=os.path.abspath(os.path.dirname(binary)), TERM='xterm-256color', HOME='/nonexistent', PATH=os.environ['PATH'],
               LANG='en_US.UTF-8' if sys.platform == 'darwin' else 'C.UTF-8', HISTFILE='/dev/null', PS1='test$ ')
    original = termios.tcgetattr(slave)
    with subprocess.Popen(command_line + [shell], stdin=slave, stdout=slave,
                          stderr=slave, env=env) as proc:
        try:
            assert select.select([master], [], [], 3)[0]
            greeting = os.read(master, 65536)
            if shell == 'bash':
                assert b'\x1b[6n' in greeting, greeting[:200]
                greeting += send(b'\x1b[7;1R', 1.95)
                assert b'\x1b[H' not in greeting and b'7;1R' not in greeting
            else:
                greeting += read_for(1.95)
                assert b'\x1b[H' in greeting, greeting[:200]
            assert b'effective;' not in greeting, greeting[:200]
            assert b'\x1b[7A' not in greeting, greeting[:200]
            typed = send('echo 日本語'.encode(), 0.75)
            check_input(typed, 8)
            success = send(b'\r')
            assert '日本語'.encode() in success and b'\x1b[92m' in success, success[:220]
            command = b'CLICOLOR_FORCE=1 ls -G "$EFFECTIVE_TEST_DIR"' if sys.platform == 'darwin' else b'ls --color=always "$EFFECTIVE_TEST_DIR"'
            listing = send(command + b'\r', 1.1)
            assert b'effective-shell' in listing and b'\x1b[92m' in listing
            assert b'\x1b[31m' in listing or b'\x1b[01;32m' in listing, listing[:500]
            if not matrix:
                assert b'38;5;' not in listing
            send(b'false')
            error = send(b'\r')
            assert b'\x1b[91m' in error, error[:200]
            read_for(0.6)
            send(b'read -s value; echo done\r', 0.6)
            hidden = send(b'sample')
            assert not hidden, hidden[:100]
            assert b'done' in send(b'\r')
            read_for(0.6)
            vim = send(b'vim -Nu NONE -i NONE -n\r', 0.7)
            assert b'1049h' in vim or b'VIM' in vim, vim[:200]
            editing = send(b'iabcdef', 0.6)
            assert b'\x1b[38;5;22m' not in editing and b'HITS' not in editing and '●'.encode() not in editing
            resumed = send(b'\x1b:q!\r', 0.8)
            for _ in range(12):
                if b'1049l' in resumed and b'\x1b7' in resumed:
                    break
                resumed += read_for(0.25)
            assert b'1049l' in resumed, resumed[-200:]
            check_input(send(b'hello', 0.75), 5)
            send(b'\x15')
            send(b'exit 7\r')
            assert proc.wait(timeout=3) == 7
            restored = termios.tcgetattr(slave)
            if sys.platform == 'darwin':
                restored[3] &= ~termios.PENDIN
                original[3] &= ~termios.PENDIN
            assert restored == original
            print(shell, 'PASS', flush=True)
        finally:
            if proc.poll() is None:
                proc.kill()
            os.close(slave)
            os.close(master)

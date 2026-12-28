from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile


def confirmed(result, text, witness):
    if not re.search(r'\b[1-9][0-9,]* distinct states found', text):
        return False
    if not re.search(r'^Finished in ', text, re.MULTILINE):
        return False
    if witness:
        return (result == 12 and
                f'Error: Invariant {witness} is violated.' in text.splitlines())
    return (result == 0 and 'Model checking completed. No error has been found.' in text
            and ', 0 states left on queue.' in text and 'Error:' not in text)


def check(work, log, witness=None):
    rule = witness or 'FactoryBatchVerdict FactoryZeroBucket'
    (work / 'FactoryBatch.cfg').write_text(
        f'SPECIFICATION FactoryHistory\nINVARIANT {rule}\nCHECK_DEADLOCK TRUE\n')
    print(f'Checking {rule}', flush=True)
    with log.open('a') as stream:
        print(f'Checking {rule}', file=stream, flush=True)
        start = stream.tell()
        result = subprocess.run(['tlc', '-workers', '1', 'FactoryBatch.tla'], cwd=work,
                                stdout=stream, stderr=subprocess.STDOUT)
    with log.open() as stream:
        stream.seek(start)
        text = stream.read()
    if not confirmed(result.returncode, text, witness):
        print(text)
        reason = f'expected a reachable violation of {witness}' if witness else rule
        sys.exit(f'FAIL independent batch contract: {reason}, TLC exit {result.returncode}, see {log}')


def main(item, tree):
    if item != 'aib16':
        return
    module = 'AssessmentAib16.tla'
    source = f'{tree}:specs/tla/assessment_{item}/{module}'
    model = subprocess.check_output(['git', 'cat-file', 'blob', source])
    logs = Path('.csf/logs') / item
    logs.mkdir(parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile(dir=logs, prefix='batch.', suffix='.log', delete=False) as file:
        log = Path(file.name)
        file.write(f'{source}\n'.encode())
    with tempfile.TemporaryDirectory(prefix='factory-batch-') as folder:
        work = Path(folder)
        (work / module).write_bytes(model)
        shutil.copyfile(Path(__file__).parent / item / 'FactoryBatch.tla', work / 'FactoryBatch.tla')
        check(work, log)
        for witness in ('NoKnownThenUnknown', 'NoUnknownThenKnown', 'NoKnownThenUnreadable',
                        'NoUnreadableThenKnown', 'NoRejectionAfterSuccess', 'NoRecovery'):
            check(work, log, witness)
    print(f'PASS independent batch contract: 2 invariants, 6 witnesses, see {log}')


if __name__ == '__main__':
    _, item, tree = sys.argv
    main(item, tree)

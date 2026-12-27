import pathlib,sys
P=pathlib.Path
root=P(sys.argv[1])
target=P('build')
source=next((root/'reference/pdn/lib/esp32-drivers/include/device/drivers/esp32-s3').glob('*http-client-driver.hpp')).read_text()
def take(start,end):
    return source[source.index(start):source.index(end,source.index(start))]
(target/'callback.inc').write_text(next(x for x in source.splitlines() if 'MAX_RETRIES =' in x)+'\n'+take('    void endAttempt(', '    void handleHttpData('))
rust=(root/'board/src/net.rs').read_text()
(target/'queue.rs').write_text(rust[rust.index('pub struct ClientQueue'):])
(target/'flash.rs').write_text((root/'tests/journal.rs').read_text().split('fn row(')[0].replace('//!','//'))

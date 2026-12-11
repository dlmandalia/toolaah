#!/usr/bin/env python3
"""G-PC probe: isolated PG16 primary + sync standby (containers, own network/volumes/port), real timings, full teardown.
Touches only resources labelled toolaah.gpc=<TS>. Never touches other containers/volumes/ports."""
import datetime, json, math, os, secrets, shutil, socket, struct, subprocess, sys, threading, time, platform
os.environ["TZ"] = "Asia/Kolkata"; time.tzset()
TS=datetime.datetime.now().strftime("%m%d%H%M%S")
LAB="toolaah.gpc="+TS
NET="gpc-net-"+TS; PRI="gpc-pg-primary-"+TS; STD="gpc-pg-standby-"+TS
VP="gpc-pri-"+TS; VS="gpc-std-"+TS
IMG="postgres:16"
OUT=sys.argv[1]
BASE=os.path.expanduser("~/.gpc-iso-"+TS)
PW=secrets.token_hex(12); RPW=secrets.token_hex(12)
def run(a,check=True,inp=None,t=300):
    r=subprocess.run(a,capture_output=True,text=True,input=inp,timeout=t)
    if check and r.returncode!=0: raise RuntimeError("cmd failed: %s\n%s"%(" ".join(a[:6]),(r.stdout+r.stderr)[-600:].replace(PW,"***").replace(RPW,"***")))
    return r.stdout.strip()
def pct(v,p):
    s=sorted(v); 
    return s[max(0,math.ceil(p/100*len(s))-1)] if s else None
def stats(v):
    return {"p50":round(pct(v,50),3),"p99":round(pct(v,99),3),"max":round(max(v),3),"samples":len(v)} if v else None
def psql(c,db="postgres",cont=None,user="postgres"):
    return run(["docker","exec","--user","postgres",cont or PRI,"psql","-U",user,"-d",db,"-Atc",c])
res={"schema":"gpc/1","gate":"G-PC","started_ist":datetime.datetime.now().strftime("%F %T IST"),
     "scope":"isolated containers on prediator (loopback/docker bridge); NOT the same-city VPS; NOT production toolaah images; NOT production data",
     "host":{"hostname":platform.node(),"kernel":platform.release(),"nproc":os.cpu_count(),"loadavg_start":open("/proc/loadavg").read().split()[:3]}}
others_before=sorted(run(["docker","ps","-aq"]).split())
vols_before=sorted(run(["docker","volume","ls","-q"]).split())
nets_before=sorted(run(["docker","network","ls","-q"]).split())
port=None
for p in range(55901,55999):
    s=socket.socket()
    try: s.bind(("127.0.0.1",p)); s.close(); port=p; break
    except OSError: s.close()
res["isolation"]={"label":LAB,"network":NET,"containers":[PRI,STD],"volumes":[VP,VS],"host_port":port,"bind":"127.0.0.1 only","image":IMG,"image_id":run(["docker","image","inspect",IMG,"--format","{{.Id}}"]),"image_pulled":False}
err=None
try:
    run(["docker","network","create","--label",LAB,NET])
    for v in (VP,VS): run(["docker","volume","create","--label",LAB,v])
    lim=["--cpus","2","--memory","2g","--label",LAB,"--network",NET]
    run(["docker","run","-d","--name",PRI,*lim,"--network-alias","primary","-p","127.0.0.1:%d:5432"%port,"-v",VP+":/var/lib/postgresql/data","-e","POSTGRES_PASSWORD="+PW,IMG,
         "-c","wal_level=replica","-c","max_wal_senders=8","-c","max_replication_slots=4","-c","hot_standby=on","-c","wal_sync_method=fdatasync","-c","synchronous_commit=on"])
    for i in range(90):
        if subprocess.run(["docker","exec",PRI,"pg_isready","-U","postgres"],capture_output=True).returncode==0 and "postgres" in subprocess.run(["docker","exec","--user","postgres",PRI,"psql","-U","postgres","-Atc","select 1"],capture_output=True,text=True).stdout+"postgres": 
            if subprocess.run(["docker","exec","--user","postgres",PRI,"psql","-U","postgres","-Atc","select 1"],capture_output=True,text=True).stdout.strip()=="1": break
        time.sleep(1)
    psql("CREATE ROLE replicator REPLICATION LOGIN PASSWORD '%s'"%RPW)
    run(["docker","exec",PRI,"bash","-c","echo 'host replication replicator all scram-sha-256' >> \"$PGDATA/pg_hba.conf\""])
    psql("select pg_reload_conf()")
    res["postgres_version"]=psql("show server_version")
    run(["docker","run","--rm","--name","gpc-bb-"+TS,"--label",LAB,"--network",NET,"--user","postgres","-v",VS+":/var/lib/postgresql/data",IMG,
         "pg_basebackup","-d","host=primary user=replicator password=%s application_name=standby_pc"%RPW,"-D","/var/lib/postgresql/data","-X","stream","-R","-C","-S","slot_pc"],t=300)
    run(["docker","run","-d","--name",STD,*lim,"-v",VS+":/var/lib/postgresql/data",IMG,"-c","hot_standby=on","-c","wal_sync_method=fdatasync"])
    for i in range(90):
        r=subprocess.run(["docker","exec","--user","postgres",STD,"psql","-U","postgres","-Atc","select pg_is_in_recovery()"],capture_output=True,text=True)
        if r.stdout.strip()=="t": break
        time.sleep(1)
    psql("ALTER SYSTEM SET synchronous_standby_names = 'ANY 1 (standby_pc)'"); psql("select pg_reload_conf()")
    for i in range(60):
        if psql("select sync_state from pg_stat_replication where application_name='standby_pc'") in ("quorum","sync"): break
        time.sleep(1)
    def health():
        rep=psql("select state||'|'||sync_state||'|'||coalesce((pg_current_wal_lsn()-flush_lsn)::bigint::text,'')||'|'||coalesce(replay_lag::text,'') from pg_stat_replication where application_name='standby_pc'")
        st,sy,lag,rl=(rep.split("|")+["","","",""])[:4]
        return {"primary_ready":subprocess.run(["docker","exec",PRI,"pg_isready","-U","postgres"],capture_output=True).returncode==0,
                "standby_ready":subprocess.run(["docker","exec",STD,"pg_isready","-U","postgres"],capture_output=True).returncode==0,
                "standby_in_recovery":psql("select pg_is_in_recovery()",cont=STD)=="t",
                "repl_state":st,"sync_state":sy,"flush_lag_bytes":int(lag) if lag else None,"replay_lag":rl or None,
                "synchronous_standby_names":psql("show synchronous_standby_names"),"synchronous_commit":psql("show synchronous_commit"),"fsync":psql("show fsync"),"wal_sync_method":psql("show wal_sync_method")}
    res["health_before"]=health()
    psql("create database gpcprobe")
    psql("create table probe(id bigserial primary key, v bytea, t timestamptz default now())",db="gpcprobe")
    run(["docker","exec","-i",PRI,"sh","-c","cat > /tmp/gpc.sql"],inp="INSERT INTO probe(v) VALUES (decode(md5(random()::text),'hex'));\n")
    os.makedirs(BASE,exist_ok=True)
    droot=run(["docker","info","-f","{{.DockerRootDir}}"])
    res["disk"]={"probe_dir":BASE,"probe_dev":run(["df","--output=source",BASE]).splitlines()[-1].strip(),"docker_root":droot,"docker_root_dev":run(["df","--output=source",droot],check=False).splitlines()[-1].strip() if os.path.exists(droot) else "unreadable(not root)"}
    def fsync_sampler(stop,out,n):
        fd=os.open(BASE+"/fs.bin",os.O_WRONLY|os.O_CREAT,0o600); os.ftruncate(fd,16*1024*1024); buf=b"x"*8192; off=0
        while len(out)<n and not stop.is_set():
            os.pwrite(fd,buf,off); t0=time.perf_counter(); os.fdatasync(fd); out.append((time.perf_counter()-t0)*1000); off=(off+8192)%(16*1024*1024)
        os.close(fd)
    def rtt_sampler(stop,out,n):
        while len(out)<n and not stop.is_set():
            try:
                s=socket.create_connection(("127.0.0.1",port),timeout=2); s.sendall(struct.pack("!II",8,80877103)); t0=time.perf_counter(); s.recv(1); out.append((time.perf_counter()-t0)*1000); s.close()
            except OSError:
                out.append(2000.0)
            time.sleep(0.002)
    def commits(prefix):
        raw=run(["docker","exec",PRI,"sh","-c","cat /tmp/%s.* 2>/dev/null"%prefix])
        return [int(l.split()[2])/1000.0 for l in raw.splitlines() if len(l.split())>=6]
    # ---- idle pass
    f,r_=[],[]; stop=threading.Event()
    fsync_sampler(stop,f,2000); rtt_sampler(stop,r_,1000)
    pb=run(["docker","exec","--user","postgres",PRI,"pgbench","-U","postgres","-d","gpcprobe","-n","-c","1","-t","500","-l","--log-prefix=/tmp/gpc_idle","-f","/tmp/gpc.sql"])
    ci=commits("gpc_idle")
    res["idle"]={"fsync_ms":stats(f),"rtt_ms":stats(r_),"commit_ms":stats(ci)}
    # ---- loaded pass: pgbench 8 clients 25s + paced 10 MB upload + host disk burst, samplers concurrent
    f2,r2=[],[]; stop=threading.Event(); 
    def uploader():
        for i in range(10):
            if stop.is_set(): break
            try: psql("insert into probe(v) values (decode(repeat('ab',1048576),'hex'))",db="gpcprobe")
            except Exception: pass
            time.sleep(1.0)
    def burst():
        fd=os.open(BASE+"/burst.bin",os.O_WRONLY|os.O_CREAT,0o600); blk=b"y"*(1024*1024)
        for i in range(200):
            if stop.is_set(): break
            os.write(fd,blk)
            if i%8==7: os.fsync(fd)
        os.close(fd)
    th=[threading.Thread(target=x) for x in (lambda:fsync_sampler(stop,f2,10**9),lambda:rtt_sampler(stop,r2,10**9),uploader,burst)]
    for t in th: t.start()
    pb2=run(["docker","exec","--user","postgres",PRI,"pgbench","-U","postgres","-d","gpcprobe","-n","-c","8","-j","2","-T","25","-l","--log-prefix=/tmp/gpc_load","-f","/tmp/gpc.sql"],t=120)
    stop.set(); [t.join() for t in th]
    cl=commits("gpc_load")
    tps=[l for l in pb2.splitlines() if l.startswith("tps")]
    res["loaded"]={"load":"pgbench 8 clients x 25 s sync-commit inserts + paced 10 MB upload (10 x 1 MB, 1/s) + 200 MB host disk burst","fsync_ms":stats(f2),"rtt_ms":stats(r2),"commit_ms":stats(cl),"pgbench_tps_line":tps[0] if tps else None}
    res["health_after"]=health()
    res["host"]["loadavg_end"]=open("/proc/loadavg").read().split()[:3]
    cw=(res["loaded"]["rtt_ms"]["p99"]+res["loaded"]["fsync_ms"]["p99"])
    res["commit_wait_ms_p99_sum"]=round(cw,3)
    th_={"rtt_p99_max_ms":40,"fsync_p99_max_ms":10,"commit_wait_flag_ms":50,"fsync_p50_min_ms":0.2}
    res["thresholds"]=th_
    chk={"replication_streaming_sync":res["health_before"]["sync_state"] in ("sync","quorum") and res["health_after"]["sync_state"] in ("sync","quorum"),
         "both_ready":all(res[k][x] for k in ("health_before","health_after") for x in ("primary_ready","standby_ready","standby_in_recovery")),
         "rtt_p99_loaded_le_40":res["loaded"]["rtt_ms"]["p99"]<=40,"fsync_p99_loaded_le_10":res["loaded"]["fsync_ms"]["p99"]<=10,
         "fsync_p50_not_lying_ge_0.2":res["idle"]["fsync_ms"]["p50"]>=0.2,"commit_wait_le_50":cw<=50}
    res["checks"]=chk; res["g_pc_pass"]=all(chk.values())
except Exception as e:
    err=str(e)[-800:]; res["error"]=err; res["g_pc_pass"]=False
finally:
    for c in (PRI,STD,"gpc-bb-"+TS): subprocess.run(["docker","rm","-f","-v",c],capture_output=True)
    for v in (VP,VS): subprocess.run(["docker","volume","rm","-f",v],capture_output=True)
    subprocess.run(["docker","network","rm",NET],capture_output=True)
    shutil.rmtree(BASE,ignore_errors=True)
    left={"containers":run(["docker","ps","-aq","--filter","label="+LAB],check=False).split(),
          "volumes":run(["docker","volume","ls","-q","--filter","label="+LAB],check=False).split(),
          "networks":run(["docker","network","ls","-q","--filter","label="+LAB],check=False).split(),
          "dir_exists":os.path.exists(BASE),
          "other_containers_unchanged":sorted(run(["docker","ps","-aq"]).split())==others_before,
          "volumes_unchanged":sorted(run(["docker","volume","ls","-q"]).split())==vols_before,
          "networks_unchanged":sorted(run(["docker","network","ls","-q"]).split())==nets_before}
    if port:
        s=socket.socket()
        try: s.bind(("127.0.0.1",port)); left["port_free"]=True
        except OSError: left["port_free"]=False
        s.close()
    res["teardown"]=left; res["torn_down_clean"]=not(left["containers"] or left["volumes"] or left["networks"] or left["dir_exists"]) and left["other_containers_unchanged"] and left["volumes_unchanged"] and left["networks_unchanged"]
    res["finished_ist"]=datetime.datetime.now().strftime("%F %T IST")
    res["production_install_done"]=False; res["real_data_loaded"]=False
    json.dump(res,open(OUT,"w"),indent=2); print(json.dumps({k:res.get(k) for k in ("g_pc_pass","torn_down_clean","error")}))

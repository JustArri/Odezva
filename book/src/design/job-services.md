# Several job services

Odezva can run jobs on several machines. Each machine runs a job service
(`odezva-runtime`) of its own. The GUI connects to all of them and sends
each run to one, either the least busy or one picked by hand. Results stay
on the machine that ran the job.

## Where the choice is made

The choice is made in the client. No broker sits between the clients and
the job services:

```
             GUI, scripts, agents
        ┌──────────┼───────────┐
        ▼          ▼           ▼
   job service  job service  job service
   (machine A)  (machine B)  (machine C)
```

- Every job service stays what it is alone: it queues its own jobs, keeps
  their results, and serves them.
- Nothing new runs anywhere, and a machine that goes down takes only its
  own jobs with it.
- A client that knows one service works unchanged.
- A script picks a service by the same rule as the GUI, from each
  service's `GET /api/status`, or it simply uses the one it knows.

**CST** does it the other way. Its front end submits to a *DC Main
Controller*, which hands jobs to the *DC Solver Servers* it knows. The
*Connected Solver Servers* dialog lists each server's memory, CPU cores and
GPUs, and lets a project be limited to some of them. That brings a central
queue, licensing control and splitting one sweep across machines.

We keep the broker out for now:

- It is one more service to run and keep alive.
- Our results would have to move to it, or through it.
- What a broker adds most, one queue across machines, matters mainly for
  parameter sweeps. Those are still to come, and a client spreading a
  sweep's jobs over the services gets most of the gain.

If a shared queue is needed later, a broker can sit in front of the job
services and speak the same API, and clients would not notice.

COMSOL's cluster sweeps and Ansys RSM follow the broker model too (a
cluster scheduler, or a Remote Solve Manager queue). Their machine lists
also pair each host with its cores and memory, which is what our status
shows.

## How busy a service is

`GET /api/status` answers:

| Field | Meaning |
|---|---|
| `name` | `--name`, or the machine's host name |
| `version` | the service's version |
| `instance` | random, new at each start: tells services apart whatever address they are known by |
| `workers` | jobs it runs at once (`--workers`) |
| `running`, `queued` | its jobs now; a split job counts not, its parts do |
| `machine.cores` | logical CPUs |
| `machine.load` | one-minute load average: processes running or waiting for a CPU |
| `machine.memory_total`, `machine.memory_available` | bytes |

The machine figures come from `/proc`. Where `/proc` is missing they are
`null`, apart from the core count.

The automatic pick considers only services that are connected and that host
the setup's solver. Among those it compares:

1. **Jobs per worker slot**, `(running + queued) / workers`. This is what
   decides how soon the job starts. Fewest wins.
2. **Machine load per core**, which breaks ties between equally queued
   services. A machine busy with other work is passed over.

Differences in load under 0.05 per core count as equal. Equal services go
to the first one listed, so runs do not hop between identical machines.

Memory is not part of the score. A job's memory need is not known before it
runs, so the figure is only shown, for picking by hand. Once solvers
estimate their memory, the pick can skip machines that would not fit the
job.

## Which service has a job

Job ids are UUIDs, unique across services. The GUI remembers which service
each job came from and sends every call about the job there: cancel,
rerun, combine, results and downloads. A rerun or a combination stays on
the service that has the source job's data.

## Configuration

`odezva-app --runtime <url>` may be repeated. The services it names are the
defaults that every browser gets. The GUI's Settings page can add services,
remove any (including the defaults), give them names, and choose between:

- **Least busy**, the default: **Run** picks as above.
- **Ask each run**: **Run** opens the list of services.

Either way, the arrow beside **Run** opens a menu that shows each service's
load and lets you pick one by hand.

These choices are kept in the browser. They are one person's view of which
machines to use, so the app's options stay the shared starting point.

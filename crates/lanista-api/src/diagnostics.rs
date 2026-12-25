//! Finds problems of the server.

use crate::app::App;
use crate::dto::{
    GetDiagnosticsResponse, GetDiagnosticsResponseCPU, GetDiagnosticsResponsePveperf,
    GetDiagnosticsResponseStoragePool,
};
use crate::http::{Answer, Ctx, fail, failed, json};
use crate::programs::run;
use anyhow::{Context, ensure};
use http::StatusCode;

pub fn get_diagnostics(ctx: &Ctx) -> Answer {
    if !ctx.caller_is_admin() {
        return Err(fail(
            StatusCode::FORBIDDEN,
            "You are not authorized to access this endpoint",
        ));
    }
    let cpu = cpu(&ctx.app).map_err(failed("Error getting CPU info"))?;
    let storage_pools = run(ctx.app.command("pvesm").arg("status"))
        .context("failed to execute pvesm status")
        .and_then(|text| storage_pools(&text))
        .context("failed to get storage pools from pvesm")
        .map_err(failed("Error getting storage pools"))?;
    let pveperf = run(&mut ctx.app.command("pveperf"))
        .context("failed to execute pveperf")
        .map_err(failed("Error getting pveperf"))?;
    let response = GetDiagnosticsResponse {
        cpu,
        storage_pools,
        pveperf: performance(&pveperf),
    };
    json(StatusCode::OK, &response)
}

/// The value of a line `name: value`.
fn value<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    text.lines()
        .filter_map(|l| l.split_once(':'))
        .find(|(n, _)| n.trim() == name)
        .map(|(_, v)| v.trim())
}

fn cpu(app: &App) -> anyhow::Result<GetDiagnosticsResponseCPU> {
    let text = run(&mut app.command("lscpu")).unwrap_or_default();
    let model = value(&text, "Model name").filter(|m| !m.is_empty());
    let cores = value(&text, "CPU(s)").and_then(|c| c.parse().ok());
    if let (Some(model), Some(cores @ 1..)) = (model, cores) {
        return Ok(GetDiagnosticsResponseCPU {
            model: model.into(),
            cores,
        });
    }
    let text = std::fs::read_to_string("/proc/cpuinfo").context("failed to get CPU model")?;
    Ok(GetDiagnosticsResponseCPU {
        model: value(&text, "model name")
            .context("failed to get CPU model")?
            .into(),
        cores: std::thread::available_parallelism()?.get() as i64,
    })
}

fn round(n: f64) -> f64 {
    (n * 100.0).round() / 100.0
}

/// Reads the table of `pvesm status`, in KiB:
/// `local  dir  active  1920514320  1428785804  394098004  74.40%`
fn storage_pools(text: &str) -> anyhow::Result<Vec<GetDiagnosticsResponseStoragePool>> {
    ensure!(
        text.contains('\n'),
        "unexpected pvesm status output: less than 2 lines"
    );
    let pool = |line: &str| {
        let fields: Vec<&str> = line.split_whitespace().collect();
        let gb = |i: usize| {
            let kib: i64 = fields.get(i)?.parse().ok()?;
            Some(round(kib as f64 / 1_048_576.0))
        };
        // A pool that is off has "N/A" there, and is left out
        let used: f64 = fields.get(6)?.trim_end_matches('%').parse().ok()?;
        Some(GetDiagnosticsResponseStoragePool {
            name: fields[0].into(),
            r#type: fields[1].into(),
            size_gb: gb(3)?,
            used_gb: gb(4)?,
            free_gb: gb(5)?,
            free_percentage: round(100.0 - used),
        })
    };
    Ok(text.lines().skip(1).filter_map(pool).collect())
}

fn performance(text: &str) -> GetDiagnosticsResponsePveperf {
    let of = |name| value(text, name).unwrap_or("").to_owned();
    GetDiagnosticsResponsePveperf {
        cpu_bogomips: of("CPU BOGOMIPS").parse().unwrap_or(0.0),
        regex_per_second: of("REGEX/SECOND").parse().unwrap_or(0),
        hd_size: of("HD SIZE"),
        buffered_reads: of("BUFFERED READS"),
        average_seek_time: of("AVERAGE SEEK TIME"),
        fsyncs_per_second: of("FSYNCS/SECOND").parse().unwrap_or(0.0),
        dns_ext: of("DNS EXT"),
    }
}

#[cfg(test)]
mod tests {
    use crate::app::testing;
    use serde_json::{Value, json};

    #[test]
    fn diagnostics() {
        let t = testing::root_app("");
        let (_, key) = t.user("JD", 2, false);
        let (_, admin) = t.user("AD", 3, true);
        assert_eq!(t.call("GET", "/diagnostics", &key, Value::Null).0, 403);
        t.program(
            "lscpu",
            "echo 'CPU(s):      8'; echo 'Model name:   Best CPU'",
        );
        t.program("pveperf", "echo 'CPU BOGOMIPS:  121375.20'; echo 'REGEX/SECOND: 7276490'; echo 'HD SIZE:  1831.55 GB (/dev/md0)'");
        t.program(
            "pvesm",
            "echo 'Name Type Status Total Used Available %'; echo 'local dir active 1920514320 1428785804 394098004 74.40%'; echo 'x dir disabled 0 0 0 N/A'",
        );
        let (status, answer) = t.call("GET", "/diagnostics", &admin, Value::Null);
        assert_eq!(status, 200);
        assert_eq!(answer["cpu"], json!({"model": "Best CPU", "cores": 8}));
        assert_eq!(
            answer["storage_pools"],
            json!([{"name": "local", "type": "dir", "size_gb": 1831.55, "used_gb": 1362.6, "free_gb": 375.84,
                "free_percentage": 25.6}])
        );
        assert_eq!(answer["pveperf"]["cpu_bogomips"], 121375.2);
        assert_eq!(answer["pveperf"]["hd_size"], "1831.55 GB (/dev/md0)");
        t.program("pveperf", "exit 2");
        let (status, answer) = t.call("GET", "/diagnostics", &admin, Value::Null);
        assert_eq!(status, 500);
        assert_eq!(
            answer["error"],
            "Error getting pveperf: failed to execute pveperf: exit status 2"
        );
    }
}

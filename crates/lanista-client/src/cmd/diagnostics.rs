use anyhow::{Context, Result};
use serde::Deserialize;

use crate::cli::{Command, Matches};
use crate::outln;
use crate::root::Ctx;
use crate::table::{Align, Table};
use crate::utils::decode;

pub fn register(root: &mut Command) {
    root.add(
        Command::new(
            "diagnostics",
            "Get system diagnostics from the Lanista server",
        )
        .long(
            "Get system diagnostics from the Lanista server including:\n\
                 - CPU information (model and cores)\n\
                 - Storage pool information (size, used, free, percentage)\n\
                 - Performance metrics from pveperf (CPU, regex, disk, network)",
        )
        .run(run),
    );
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Diagnostics {
    cpu: Cpu,
    storage_pools: Vec<Pool>,
    pveperf: Performance,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Cpu {
    model: String,
    cores: i64,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Pool {
    name: String,
    r#type: String,
    size_gb: f64,
    used_gb: f64,
    free_gb: f64,
    free_percentage: f64,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Performance {
    cpu_bogomips: f64,
    regex_per_second: i64,
    hd_size: String,
    buffered_reads: String,
    average_seek_time: String,
    fsyncs_per_second: f64,
    dns_ext: String,
}

fn run(ctx: &mut Ctx, _: &Matches) -> Result<()> {
    let answer = ctx.client()?.get("/diagnostics");
    let found: Diagnostics =
        decode(&ctx.finish(answer)?).context("Failed to parse diagnostics response")?;
    outln!(
        "\n=== CPU Information ===\nModel: {}\nCores: {}",
        found.cpu.model,
        found.cpu.cores
    );
    if !found.storage_pools.is_empty() {
        outln!("\n=== Storage Pools ===");
        let header = [
            "Name",
            "Type",
            "Size (GB)",
            "Used (GB)",
            "Free (GB)",
            "Free %",
        ];
        let mut table = Table::new(header).align(Align::Left);
        for pool in found.storage_pools {
            let [size, used, free] =
                [pool.size_gb, pool.used_gb, pool.free_gb].map(|n| format!("{n:.2}"));
            table.row([
                pool.name,
                pool.r#type,
                size,
                used,
                free,
                format!("{:.2}%", pool.free_percentage),
            ]);
        }
        table.print();
    }
    let perf = found.pveperf;
    outln!("\n=== Performance Metrics (pveperf) ===");
    outln!("CPU BOGOMIPS:      {:.2}", perf.cpu_bogomips);
    outln!("REGEX/SECOND:      {}", perf.regex_per_second);
    outln!("HD SIZE:           {}", perf.hd_size);
    outln!("BUFFERED READS:    {}", perf.buffered_reads);
    outln!("AVERAGE SEEK TIME: {}", perf.average_seek_time);
    outln!("FSYNCS/SECOND:     {:.2}", perf.fsyncs_per_second);
    outln!("DNS EXT:           {}\n", perf.dns_ext);
    Ok(())
}

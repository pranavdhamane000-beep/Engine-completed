use crate::manifest::GpuMemoryReport;
use crate::{ExportError, ExportResult};
use anim_render::memory::dxgi::{hints_from_adapter, DxgiTelemetry};
use anim_render::memory::{BudgetTelemetry, IdentityState};

pub(crate) struct GpuMemorySampler {
    telemetry: DxgiTelemetry,
    pub(crate) report: GpuMemoryReport,
}

impl GpuMemorySampler {
    pub(crate) fn start(adapter: &wgpu::Adapter) -> ExportResult<Self> {
        let telemetry = DxgiTelemetry::resolve(&hints_from_adapter(adapter))
            .map_err(|error| ExportError::GpuTelemetry(error.to_string()))?
            .ok_or_else(|| {
                ExportError::GpuTelemetry("could not correlate the render adapter".into())
            })?;
        let IdentityState::Resolved(identity) = telemetry.identity_state() else {
            return Err(ExportError::GpuTelemetry("adapter identity is unresolved".into()));
        };
        let mut sampler = Self {
            telemetry,
            report: GpuMemoryReport {
                adapter_luid: identity.luid,
                dedicated_memory_bytes: identity.dedicated_video_memory,
                samples: 0,
                sampled_peak_usage_bytes: 0,
                sampled_min_budget_bytes: u64::MAX,
                sampled_max_over_budget_bytes: 0,
            },
        };
        sampler.sample()?;
        Ok(sampler)
    }

    pub(crate) fn sample(&mut self) -> ExportResult<()> {
        let (budget, usage) = self
            .telemetry
            .budget_and_usage()
            .map_err(|error| ExportError::GpuTelemetry(error.to_string()))?;
        if budget == 0 {
            return Err(ExportError::GpuTelemetry(
                "DXGI returned a zero local budget".into(),
            ));
        }
        let report = &mut self.report;
        report.samples += 1;
        report.sampled_peak_usage_bytes = report.sampled_peak_usage_bytes.max(usage);
        report.sampled_min_budget_bytes = report.sampled_min_budget_bytes.min(budget);
        report.sampled_max_over_budget_bytes =
            report.sampled_max_over_budget_bytes.max(usage.saturating_sub(budget));
        Ok(())
    }
}

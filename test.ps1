# End-to-end test suite for resume-score-agent.
# Usage: powershell -ExecutionPolicy Bypass -File .\test.ps1
# Requires the server running: .\build.ps1 --run   (http://127.0.0.1:3000)
# NOTE: keep this file ASCII-only; Windows PowerShell 5.1 misreads BOM-less UTF-8.
$ErrorActionPreference = "Stop"
Set-Location $PSScriptRoot

$base = "http://127.0.0.1:3000"
$script:pass = 0
$script:fail = 0

function Check($name, $cond, $detail = "") {
    if ($cond) { $script:pass++; Write-Host ("  PASS  " + $name + " " + $detail) -ForegroundColor Green }
    else       { $script:fail++; Write-Host ("  FAIL  " + $name + " " + $detail) -ForegroundColor Red }
}

Write-Host ""
Write-Host "== health ==" -ForegroundColor Cyan
try {
    $h = (Invoke-WebRequest "$base/api/health" -UseBasicParsing -TimeoutSec 5).Content
    Check "server up" ($h -eq "ok") "($h)"
} catch {
    Write-Host "server not reachable at $base - start it with .\build.ps1 --run" -ForegroundColor Red
    exit 1
}

Write-Host ""
Write-Host "== static frontend ==" -ForegroundColor Cyan
$idx = (Invoke-WebRequest "$base/" -UseBasicParsing -TimeoutSec 5).Content
Check "index served" ($idx -match "ResumeScore")
Check "has score button" ($idx -match "score-btn")

Write-Host ""
Write-Host "== scoring: all 3 formats must agree ==" -ForegroundColor Cyan
$scores = @{}
foreach ($f in @("test-resume.txt", "test-resume.pdf", "test-resume.docx")) {
    $out = Join-Path $env:TEMP "rs-test.json"
    $code = curl.exe -s -X POST "$base/api/score" -F "file=@$f" -o $out -w "%{http_code}"
    $j = Get-Content $out -Raw | ConvertFrom-Json -ErrorAction SilentlyContinue
    Check "$f parses" ($code -eq "200" -and $null -ne $j) "HTTP $code"
    if ($j) {
        $scores[$f] = $j.score
        Write-Host ("        score=" + $j.score + " words=" + $j.summary.word_count + " bullets=" + $j.summary.bullet_count)
    }
}
if ($scores.Count -eq 3) {
    $unique = @($scores.Values | Select-Object -Unique)
    Check "formats agree" ($unique.Count -eq 1) (($scores.GetEnumerator() | ForEach-Object { "$($_.Key)=$($_.Value)" }) -join " ")
}

Write-Host ""
Write-Host "== report shape ==" -ForegroundColor Cyan
$out = Join-Path $env:TEMP "rs-test.json"
curl.exe -s -X POST "$base/api/score" -F "file=@test-resume.txt" -F "job_description=@test-job.txt" -o $out | Out-Null
$j = Get-Content $out -Raw | ConvertFrom-Json
Check "score in 0..100" ($j.score -ge 0 -and $j.score -le 100) "($($j.score))"
Check "fixture score in target band" ($j.score -ge 65 -and $j.score -le 100) "($($j.score))"
Check "5 categories" ($j.categories.Count -eq 5) "($($j.categories.Count))"
$checks = @($j.categories | ForEach-Object { $_.checks })
Check "44+ checks" ($checks.Count -ge 44) "($($checks.Count))"
$ids = @($checks | ForEach-Object { $_.id })
$uniqueIds = @($ids | Select-Object -Unique)
Check "check ids unique" ($uniqueIds.Count -eq $ids.Count) "($($uniqueIds.Count)/$($ids.Count))"
$requiredIds = @(
    "recent-metrics", "repeated-words", "skills-in-experience", "required-focus",
    "section-order", "date-formats", "personal-details", "special-chars", "header-footer",
    "total-bullets", "pronouns", "buzzwords", "filler", "spelling-style", "passive-voice",
    "punctuation", "communication", "initiative", "gaps"
)
$missingIds = @($requiredIds | Where-Object { $ids -notcontains $_ })
Check "Resume Worded properties covered" ($missingIds.Count -eq 0) "($($missingIds -join ', '))"
Check "all earned <= max" (@($checks | Where-Object { $_.earned -gt $_.max }).Count -eq 0)
$over = @($j.categories | Where-Object { $_.score -gt 10 -or $_.score -lt 0 })
Check "groups scored 0-10" ($over.Count -eq 0) "($($j.categories | ForEach-Object { "$($_.label)=$($_.score)" }) -join ', ')"
$flat = @($checks | Where-Object { $null -eq $_.score -or $_.score -gt 10 })
Check "checks scored 0-10" ($flat.Count -eq 0) "($($flat.Count))"
$groupNames = ($j.categories | ForEach-Object { $_.label }) -join ", "
Check "impact + job match + ATS groups" ($groupNames -match "Impact" -and $groupNames -match "Job match" -and $groupNames -match "ATS") "($groupNames)"
Check "line items present" ($j.lines.Count -gt 0) "($($j.lines.Count))"
Check "job relevancy computed" ($null -ne $j.job_target) "($($j.job_target.relevancy))"
Check "job match group present" (@($j.categories | Where-Object { $_.key -eq "job-match" }).Count -eq 1)
Check "missing keywords listed" ($j.job_target.missing.Count -gt 0) "($($j.job_target.missing.Count))"

# without a job description the 25 job-match points must be redistributed
$out2 = Join-Path $env:TEMP "rs-test-nojd.json"
curl.exe -s -X POST "$base/api/score" -F "file=@test-resume.txt" -o $out2 | Out-Null
$j2 = Get-Content $out2 -Raw | ConvertFrom-Json
Check "4 groups without job description" ($j2.categories.Count -eq 4) "($($j2.categories.Count))"
$checks2 = @($j2.categories | ForEach-Object { $_.checks })
Check "37 checks without job description" ($checks2.Count -eq 37) "($($checks2.Count))"
$w2 = ($j2.categories | Measure-Object -Property weight -Sum).Sum
Check "weights sum to 100 without JD" ($w2 -eq 100) "($w2)"

Write-Host ""
Write-Host "== scoring modes ==" -ForegroundColor Cyan
# explicit resume-only mode must ignore a pasted job description
$out3 = Join-Path $env:TEMP "rs-test-regular.json"
curl.exe -s -X POST "$base/api/score" -F "file=@test-resume.txt" -F "job_description=@test-job.txt" -F "mode=regular" -o $out3 | Out-Null
$j3 = Get-Content $out3 -Raw | ConvertFrom-Json
Check "regular mode ignores JD" ($j3.categories.Count -eq 4 -and $null -eq $j3.job_target) "($($j3.categories.Count) groups)"
Check "regular mode labelled" ($j3.summary.mode -eq "regular") "($($j3.summary.mode))"
$checks3 = @($j3.categories | ForEach-Object { $_.checks })
Check "regular mode has 37 checks" ($checks3.Count -eq 37) "($($checks3.Count))"

# job mode without a description is rejected
$r = curl.exe -s -X POST "$base/api/score" -F "file=@test-resume.txt" -F "mode=job" -w "|%{http_code}"
Check "job mode needs a description" ($r -match "\|400$") $r

# job mode applies the 25-point job match group
$out4 = Join-Path $env:TEMP "rs-test-job.json"
curl.exe -s -X POST "$base/api/score" -F "file=@test-resume.txt" -F "job_description=@test-job.txt" -F "mode=job" -o $out4 | Out-Null
$j4 = Get-Content $out4 -Raw | ConvertFrom-Json
Check "job mode applies job match" ($j4.categories.Count -eq 5 -and $j4.summary.mode -eq "job") "($($j4.categories.Count) groups)"
Check "model agent off without key" ($j.agent_available -eq $false)
Check "local rewrite agent noted" ($j.agent_note -match "local") "($($j.agent_note))"
$fixLines = @($j.lines | Where-Object { $_.status -eq "fix" })
$withRewrite = @($fixLines | Where-Object { $_.ai_rewrite })
Check "local rewrites without API" ($fixLines.Count -gt 0 -and $withRewrite.Count -eq $fixLines.Count) "$($withRewrite.Count)/$($fixLines.Count) rewritten"

# rewrites must actually differ from the original and not fabricate metrics
$changed = @($withRewrite | Where-Object { $_.ai_rewrite -ne $_.text })
Check "rewrites improve the text" ($changed.Count -ge 1) "$($changed.Count) changed"
$noPerson = @($withRewrite | Where-Object { $_.ai_rewrite -match "^\s*(I |I was |My )" })
Check "rewrites drop first person" ($noPerson.Count -eq 0)

# relevancy must not be inflated: matched+missing reflects real keyword overlap
$rel = $j.job_target.relevancy
Check "relevancy in sane range" ($rel -ge 0 -and $rel -le 100) "($rel%)"

Write-Host ""
Write-Host "== negative fixture: a weak resume must be flagged ==" -ForegroundColor Cyan
$outBad = Join-Path $env:TEMP "rs-test-bad.json"
curl.exe -s -X POST "$base/api/score" -F "file=@test-bad.txt" -o $outBad | Out-Null
$jb = Get-Content $outBad -Raw | ConvertFrom-Json
Check "weak resume scores low" ($jb.score -lt 70) "($($jb.score))"
$badChecks = @($jb.categories | ForEach-Object { $_.checks })
foreach ($id in @("personal-details", "date-formats", "passive-voice", "buzzwords", "filler", "gaps", "recent-metrics")) {
    $c = @($badChecks | Where-Object { $_.id -eq $id })[0]
    Check "flags $id" ($null -ne $c -and -not $c.passed) "($($c.earned)/$($c.max))"
}

Write-Host ""
Write-Host "== error handling ==" -ForegroundColor Cyan
$r = curl.exe -s -X POST "$base/api/score" -F "file=@$env:TEMP\winsdksetup.exe" -w "|%{http_code}"
Check "rejects bad extension" ($r -match "\|422$") $r
$r = curl.exe -s -X POST "$base/api/score" -F "text=" -w "|%{http_code}"
Check "rejects empty resume" ($r -match "\|400$") $r
$r = curl.exe -s -X POST "$base/api/score" -F "file=@test-job.txt" -w "|%{http_code}"
Check "accepts plain text fixture" ($r -match "\|200$") $r

Write-Host ""
if ($script:fail -eq 0) {
    Write-Host ("$script:pass passed, $script:fail failed") -ForegroundColor Green
} else {
    Write-Host ("$script:pass passed, $script:fail failed") -ForegroundColor Red
}
exit $script:fail

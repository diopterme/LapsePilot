//! 실제 시간으로 돈다. 간격을 넉넉히 넓혀 느린 CI에서도 흔들리지 않게 했다.

use std::sync::OnceLock;

use super::*;

type Times = Arc<Mutex<Vec<Instant>>>;

fn fixed(s: f64) -> Interval {
    Box::new(move || s)
}

fn recording() -> (Times, Fire) {
    let fired: Times = Arc::default();
    let seen = fired.clone();
    (
        fired,
        Box::new(move || {
            seen.lock().push(Instant::now());
            Ok(())
        }),
    )
}

fn gaps(fired: &Times) -> Vec<f64> {
    fired.lock().windows(2).map(|w| (w[1] - w[0]).as_secs_f64()).collect()
}

fn sleep(s: f64) {
    thread::sleep(Duration::from_secs_f64(s));
}

#[test]
fn 실제로_일정_간격으로_누른다() {
    let (fired, fire) = recording();
    let clock = CaptureClock::new(fixed(0.1), fire, None, None, None);
    let started = Instant::now();
    clock.start();
    sleep(0.55);
    clock.stop();
    let expected = started.elapsed().as_secs_f64() / 0.1 + 1.0;
    let count = fired.lock().len() as f64;
    assert!((expected - 1.5..=expected + 0.5).contains(&count), "{count} / {expected}");
    assert!(gaps(&fired).iter().all(|g| 0.05 < *g && *g < 0.15), "{:?}", gaps(&fired));
}

#[test]
fn 누르기가_늦어도_밀리지_않고_빠진_칸을_알린다() {
    let fired: Times = Arc::default();
    let skipped = Arc::new(Mutex::new(vec![]));
    let (seen, skips) = (fired.clone(), skipped.clone());
    let slow_fire: Fire = Box::new(move || {
        let count = {
            let mut fired = seen.lock();
            fired.push(Instant::now());
            fired.len()
        };
        if count == 2 {
            sleep(0.25); // 두 칸 넘게 막힘
        }
        Ok(())
    });
    let on_skip: OnSkip = Box::new(move |n| skips.lock().push(n));
    let clock = CaptureClock::new(fixed(0.1), slow_fire, Some(on_skip), None, None);
    let t0 = Instant::now();
    clock.start();
    sleep(0.75);
    clock.stop();
    assert!(skipped.lock().first().is_some_and(|n| *n >= 2), "{:?}", skipped.lock());
    // 늦은 뒤에도 시작 기준 격자 위에서 누른다
    let offsets: Vec<f64> =
        fired.lock()[2..].iter().map(|t| (*t - t0).as_secs_f64()).map(|s| (s / 0.1).round() * 0.1 - s).collect();
    assert!(!offsets.is_empty() && offsets.iter().all(|o| o.abs() < 0.04), "{offsets:?}");
}

#[test]
fn 누르다_예외가_나도_시계는_계속_간다() {
    let count = Arc::new(Mutex::new(0));
    let errors = Arc::new(Mutex::new(vec![]));
    let (n, seen) = (count.clone(), errors.clone());
    let boom: Fire = Box::new(move || {
        *n.lock() += 1;
        Err("x".into())
    });
    let on_error: OnError = Box::new(move |exc| seen.lock().push(exc));
    let clock = CaptureClock::new(fixed(0.03), boom, None, Some(on_error), None);
    clock.start();
    sleep(0.2);
    clock.stop();
    assert!(*count.lock() >= 3);
    assert_eq!(errors.lock().first().map(String::as_str), Some("x"));
}

#[test]
fn 누르다_패닉이_나도_시계는_계속_간다() {
    let count = Arc::new(Mutex::new(0));
    let errors = Arc::new(Mutex::new(vec![]));
    let (n, seen) = (count.clone(), errors.clone());
    let boom: Fire = Box::new(move || {
        *n.lock() += 1;
        panic!("셔터 없음")
    });
    let on_error: OnError = Box::new(move |exc| seen.lock().push(exc));
    let clock = CaptureClock::new(fixed(0.03), boom, None, Some(on_error), None);
    clock.start();
    sleep(0.2);
    clock.stop();
    assert!(*count.lock() >= 3);
    assert_eq!(errors.lock().first().map(String::as_str), Some("셔터 없음"));
}

#[test]
fn 멈추면_스레드가_끝난다() {
    let clock = CaptureClock::new(fixed(10.0), Box::new(|| Ok(())), None, None, None);
    clock.start();
    let started = Instant::now();
    clock.stop();
    assert!(started.elapsed() < Duration::from_secs(1));
    assert!(!clock.running());
}

#[test]
fn 다음_셔터까지_남은_초를_알려준다() {
    let clock = CaptureClock::new(fixed(10.0), Box::new(|| Ok(())), None, None, None);
    assert_eq!(clock.seconds_to_next(), None); // 안 돌 때
    clock.start();
    sleep(0.05);
    let left = clock.seconds_to_next().unwrap();
    clock.stop();
    assert!(9.0 < left && left < 10.0, "{left}");
    assert_eq!(clock.seconds_to_next(), None); // 멈춘 뒤
}

#[test]
fn 이어받은_시각까지_기다렸다_누른다() {
    let (fired, fire) = recording();
    let clock = CaptureClock::new(fixed(10.0), fire, None, None, Some(0.3));
    clock.start();
    sleep(0.05);
    let left = clock.seconds_to_next().unwrap();
    assert!(fired.lock().is_empty() && 0.0 < left && left < 0.3, "{left}");
    sleep(0.5);
    clock.stop();
    assert_eq!(fired.lock().len(), 1);
}

/// 간격 랩핑. 인터벌이 변해도 곱셈이 아니라 한 칸씩 더해 나간다.
#[test]
fn 인터벌을_함수로_주면_칸마다_다시_묻는다() {
    const EXPECTED: [f64; 4] = [0.08, 0.12, 0.16, 0.20];
    let (fired, fire) = recording();
    let mut asked = 0;
    let interval_at: Interval = Box::new(move || {
        asked += 1;
        EXPECTED[(asked - 1).min(EXPECTED.len() - 1)]
    });
    let clock = CaptureClock::new(interval_at, fire, None, None, None);
    clock.start();
    sleep(0.84);
    clock.stop();
    let gaps = gaps(&fired);
    assert!(gaps.len() >= 4, "{gaps:?}");
    assert!(gaps.iter().zip(EXPECTED).all(|(gap, expected)| (gap - expected).abs() < 0.04), "{gaps:?}");
}

#[test]
fn 알림_안에서_멈춰도_막히지_않고_더_누르지_않는다() {
    let slot: Arc<OnceLock<Arc<CaptureClock>>> = Arc::default();
    let fired = Arc::new(Mutex::new(0));
    let errors = Arc::new(Mutex::new(0));
    let (n, seen, me) = (fired.clone(), errors.clone(), slot.clone());
    let boom: Fire = Box::new(move || {
        *n.lock() += 1;
        Err("x".into())
    });
    let on_error: OnError = Box::new(move |_| {
        *seen.lock() += 1;
        me.get().expect("시계").stop(); // 빠지면 멈춤 — 시계 스레드 안에서 부른다
    });
    let clock = Arc::new(CaptureClock::new(fixed(0.03), boom, None, Some(on_error), None));
    assert!(slot.set(clock.clone()).is_ok());
    clock.start();
    sleep(0.2);
    assert_eq!((*fired.lock(), *errors.lock()), (1, 1));
    assert!(!clock.running());
}

#[test]
fn 실패_알림이_패닉해도_시계는_계속_간다() {
    // 시계 스레드가 죽으면 화면은 "촬영 중"인데 셔터가 안 눌린다 (검토 11)
    let count = Arc::new(Mutex::new(0));
    let n = count.clone();
    let failing: Fire = Box::new(move || {
        *n.lock() += 1;
        Err("셔터 없음".into())
    });
    let on_error: OnError = Box::new(|_| panic!("기록 실패"));
    let clock = CaptureClock::new(fixed(0.03), failing, None, Some(on_error), None);
    clock.start();
    sleep(0.2);
    assert!(clock.running());
    clock.stop();
    assert!(*count.lock() >= 3);
}

#[test]
fn 간격을_못_물어도_시계는_계속_간다() {
    let (fired, fire) = recording();
    let calls = Arc::new(Mutex::new(0));
    let c = calls.clone();
    let interval: Interval = Box::new(move || {
        *c.lock() += 1;
        if *c.lock() == 2 {
            panic!("간격 계산 실패");
        }
        0.03
    });
    let clock = CaptureClock::new(interval, fire, None, None, None);
    clock.start();
    sleep(0.25);
    clock.stop();
    assert!(fired.lock().len() >= 3);
}

#[test]
fn 켜자마자_다음_셔터까지_남은_초가_있다() {
    let (_, fire) = recording();
    let clock = CaptureClock::new(fixed(10.0), fire, None, None, Some(4.0));
    clock.start();
    assert!(clock.seconds_to_next().is_some_and(|s| (s - 4.0).abs() < 0.5));
    clock.stop();
}

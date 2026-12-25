const reducedMotion = window.matchMedia('(prefers-reduced-motion: reduce)');

export const introducePage = () => {
    if (reducedMotion.matches || !Element.prototype.animate || !window.IntersectionObserver) return;

    const entrances = new Map();
    const offsets = {
      up: 'translateY(28px)',
      down: 'translateY(-10px)',
      fade: 'none',
    };
    const observer = new IntersectionObserver(entries => {
      entries.forEach(entry => {
        if (!entry.isIntersecting) return;
        entrances.get(entry.target)?.play();
        observer.unobserve(entry.target);
      });
    }, { threshold: .15, rootMargin: '0px 0px -28px 0px' });

    const reveal = (selector, direction = 'up', delay = 0, stagger = 0, immediate = false) => {
      document.querySelectorAll(selector).forEach((element, index) => {
        const from = { opacity: 0 };
        const to = { opacity: 1 };
        if (direction !== 'fade') {
          from.transform = offsets[direction];
          to.transform = 'none';
        }
        const animation = element.animate([from, to], {
          duration: 800,
          delay: delay + index * stagger,
          easing: 'cubic-bezier(.2, .7, .2, 1)',
          fill: 'both',
        });
        animation.pause();
        entrances.set(element, animation);
        animation.onfinish = () => {
          // Release the effect so hover transforms, menus and video controls keep their normal behaviour.
          entrances.delete(element);
          animation.cancel();
        };
        if (immediate) animation.play();
        else observer.observe(element);
      });
    };

    reveal('.site-header', 'down', 0, 0, true);
    reveal('.hero h1', 'up', 100, 0, true);
    reveal('.hero-support', 'up', 250, 0, true);
    reveal('.demo-pair', 'up', 400, 0, true);
    reveal('.demo-toolbar', 'fade', 600, 0, true);
    reveal('.room-section h2', 'up');
    reveal('.room-feature', 'up');

    // Keyboard navigation must never land on a control waiting to appear.
    document.addEventListener('focusin', event => {
      if (!event.target.matches(':focus-visible')) return;
      entrances.forEach((animation, element) => {
        if (element.contains(event.target)) {
          animation.cancel();
          entrances.delete(element);
          observer.unobserve(element);
        }
      });
    });
    reducedMotion.addEventListener('change', () => {
      if (!reducedMotion.matches) return;
      observer.disconnect();
      entrances.forEach(animation => animation.cancel());
      entrances.clear();
    });
  };
